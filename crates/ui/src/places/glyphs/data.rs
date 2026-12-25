//! What Glyphs knows of the font beside its letters: how many carry which mark, what the followed languages and the
//! ready-made sets lack, and the person's own sets. Each is worked out when the font changes, never in a pass that changes nothing.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use egui::Color32;
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::font_view::{FONT_FILTERS, font_filters};
use glyphcraft_engine::cmd::status::{self, StatusDef};
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_engine::joined_letters;
use glyphcraft_engine::language_list::Entry;
use glyphcraft_engine::ready_letters::{self, Letter};
use glyphcraft_engine::settings::Reserved;
use glyphcraft_glyphquery::{Filter, Property, RuleNode, RuleTree, RuleValue, default_filters};
use glyphcraft_model::glyphdata::{Case, Category, GlyphData, MAX_NAME_BYTES};
use glyphcraft_model::{Features, Font, FontInfo, Glyph, glyph_order};
use serde_json::{Value, json};

use super::GlyphsWords;
use super::forms::Forms;
use super::joins::{Names, Split, splits};
use crate::app::models::incompatibility::WORK_PER_PASS;
use crate::app::sidebar::{path_value, unique_name};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::shared::doc::Doc;
use crate::places::shared::labels::{LABELS, mark_of};
use crate::places::shared::language_list::{key_of, plain_id};
use crate::places::shared::languages::MAX_FOLLOWED;
use crate::places::shared::letters::LetterWords;
use crate::places::shared::mine::Shelf;
use crate::places::shared::order::{Kind, Order, blank, separator};
use crate::places::shared::ready_sets::{Ready, ReadySet};
use crate::places::shared::scripts::is_drawn;

/// Most missing letters looked up of what is typed, and of all followed languages together.
pub const MAX_WISHES: usize = 500;
/// Most missing letters of one set or language: more than the largest has, so that one press adds all of them.
pub const MAX_LACKS: usize = 40_000;
/// Most ready-made sets the left pane shows.
const MAX_SETS: usize = 8;
/// Most languages suggested in the left pane until the person chooses.
pub const SUGGESTED: usize = 8;
/// How many of them, in each script, stand there for having the most letters.
const RICHEST: usize = 2;
/// A language the font nearly has lacks at most one letter in this many.
const NEARLY: usize = 6;
/// Most letters a search shows.
pub const FOUND: usize = 2_000;
/// Most own sets listed, and how deep folders of them are read.
const MAX_OWN: usize = 256;
const DEPTH: usize = 8;

/// The ligatures whose character has a name of its own, by the name that joins their letters. The generated liga takes them
/// under the character's name only (`autoFeature.liga`): the other name goes to dlig, which is off in most texts.
pub const STANDARD: [(&str, char); 2] = [("f_i", '\u{FB01}'), ("f_l", '\u{FB02}')];

/// A letter the font does not have.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub name: Arc<str>,
    pub code: Option<u32>,
    pub kind: Kind,
    /// The letters it is made of, as the font calls those it has.
    pub parts: Vec<Arc<str>>,
    /// The parts the font lacks.
    pub away: Vec<Arc<str>>,
    /// The font has every part.
    pub made: bool,
    /// The glyph data does not say by these names what it is made of, so whoever adds the letter must.
    pub renamed: bool,
    /// Its name is of the font's own kind, not that of the glyph data.
    pub own: bool,
    /// It joins its neighbours, and a rule of the font takes it apart into its parts, which have the joined forms.
    pub by_rule: bool,
    /// The glyph data knows it: an unassigned code point is not known.
    pub known: bool,
}

impl Wish {
    /// The character, as the window's own font writes it.
    pub fn sign(&self) -> String {
        sign(self.code).unwrap_or_default()
    }
}

/// What comes out when letters are added together. A letter is built when the font has its parts, or gets them in the same
/// step; the others come in empty.
#[derive(Default)]
pub struct Plan {
    /// The letters as they are added: parts before what is built from them.
    pub wishes: Vec<Rc<Wish>>,
    pub built: HashSet<Arc<str>>,
}

impl Plan {
    pub fn of(wishes: impl IntoIterator<Item = Rc<Wish>>) -> Plan {
        let mut wishes: Vec<Rc<Wish>> = wishes.into_iter().collect();
        let all: HashSet<Arc<str>> = wishes.iter().map(|w| Arc::clone(&w.name)).collect();
        let whole = |w: &&Rc<Wish>| !w.parts.is_empty() && w.away.iter().all(|p| all.contains(p));
        let built: HashSet<Arc<str>> = wishes.iter().filter(whole).map(|w| Arc::clone(&w.name)).collect();
        wishes.sort_by_key(|w| (built.contains(&w.name), w.parts.iter().any(|p| built.contains(p))));
        Plan { wishes, built }
    }

    /// How many come in empty.
    pub fn empty(&self) -> usize {
        self.wishes.len().saturating_sub(self.built.len())
    }

    /// Whether the letters keep names that are not those of the glyph data.
    pub fn keeps_names(&self) -> bool {
        self.wishes.iter().any(|w| w.own)
    }

    /// The text Add Glyphs takes.
    pub fn text(&self) -> String {
        let item = |w: &Rc<Wish>| {
            if w.renamed && self.built.contains(&w.name) { format!("{}={}", w.parts.join("+"), w.name) } else { w.name.to_string() }
        };
        self.wishes.iter().map(item).collect::<Vec<String>>().join(" ")
    }
}

/// Whether a letter of the font is finished: something is drawn, or nothing has to be.
fn stands(glyph: &Glyph) -> bool {
    is_drawn(glyph) || glyph.unicodes.first().is_some_and(|c| blank(*c))
}

/// `code` as text that can be written on its own.
pub fn sign(code: Option<u32>) -> Option<String> {
    code.filter(|c| !blank(*c)).and_then(char::from_u32).map(String::from)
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
    /// In English: it is translated where it is drawn.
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
    /// Nothing drawn.
    Empty,
    /// A language, by [`key_of`].
    Language(String),
    /// A ready-made set, by its id.
    Ready(String),
    /// One of the person's own sets, by its path.
    Own(Vec<String>),
    Shown(Rc<Shown>),
    /// A side no longer agrees with what it follows.
    Stale,
    /// The masters don't match, so weights between them can't be calculated.
    Unmatched,
    /// Checks found a fault in them.
    Issues,
    Tag(String),
    /// One of the font's own statuses, by its code.
    Status(i64),
}

impl Set {
    /// Whether the list changes with facts of the letters, not only with the letters there are.
    pub fn follows_facts(&self) -> bool {
        matches!(
            self,
            Set::Mark(_)
                | Set::Noted
                | Set::Changed
                | Set::Off
                | Set::Empty
                | Set::Stale
                | Set::Unmatched
                | Set::Issues
                | Set::Tag(_)
                | Set::Status(_)
        )
    }

    /// Sets of one group add up when they show together; those of several groups narrow each other.
    fn group(&self) -> u8 {
        match self {
            Set::All | Set::Kind(_) | Set::Shown(_) => 0,
            Set::Missing | Set::Mark(_) | Set::Noted | Set::Changed | Set::Off | Set::Empty | Set::Stale | Set::Unmatched | Set::Issues => 1,
            Set::Status(_) => 1,
            Set::Tag(_) => 2,
            Set::Ready(_) | Set::Own(_) => 3,
            Set::Language(_) => 4,
        }
    }
}

/// How the letters are sorted: by kind and alphabet, or in one list. By a column is what the table does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Alphabet,
    Unicode,
    Name,
    /// The order of the glyphs in the file.
    Font,
}

/// What the grid is asked to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Showing {
    pub set: Set,
    /// More sets that show with it.
    pub also: Vec<Set>,
    pub find: String,
    /// The accented letters stand beside the letter they are made of.
    pub beside: bool,
    pub sort: Sort,
    /// Letters the font lacks stay out.
    pub hide_missing: bool,
}

impl Showing {
    /// Whether the list changes with facts of the letters, not only with the letters there are.
    pub fn follows_facts(&self) -> bool {
        self.set.follows_facts() || self.also.iter().any(Set::follows_facts)
    }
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
    pub(super) fn new(title: impl Into<String>, items: Vec<Item>) -> Section {
        let has = items.iter().filter(|i| matches!(i, Item::Has(_))).count();
        Section { title: title.into(), items, has }
    }
}

/// How many letters are in which state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// By label, in their order.
    pub marks: [usize; LABELS],
    pub noted: usize,
    pub off: usize,
    /// Glyphs with no outline and no component in any drawing, the blanks left out.
    pub empty: usize,
    /// The last day a letter changed, as `2026-12-24`, and how many did.
    pub day: Option<String>,
    pub changed: usize,
    /// The tags in use, with how many letters have each.
    pub tags: BTreeMap<String, usize>,
    /// The font's own statuses in its order, with how many letters are in each.
    pub own: Vec<(StatusDef, usize)>,
}

/// The color of a status.
pub fn tint([r, g, b, a]: [f64; 4]) -> Color32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(byte(r), byte(g), byte(b), byte(a))
}

/// The day a glyph's last change names.
fn day_of(change: Option<&String>) -> Option<&str> {
    change.and_then(|t| t.get(..10)).filter(|t| t.chars().all(|c| c.is_ascii_digit() || c == '-'))
}

/// Whether nothing is drawn in a glyph that should have something.
fn is_empty(glyph: &Glyph) -> bool {
    glyph.layers.iter().all(|l| l.shapes.is_empty()) && !glyph.unicodes.first().is_some_and(|c| blank(*c))
}

impl Facts {
    fn of(doc: &Doc) -> Facts {
        let mut facts = Facts { own: status::definitions(&doc.font).into_iter().map(|def| (def, 0)).collect(), ..Facts::default() };
        let defs: Vec<StatusDef> = facts.own.iter().map(|(def, _)| def.clone()).collect();
        let glyphs = || doc.order.entries.iter().filter_map(|e| doc.font.glyph(&e.name));
        for glyph in glyphs() {
            if let Some(count) = mark_of(glyph.info.color.as_ref()).and_then(|m| facts.marks.get_mut(m)) {
                *count += 1;
            }
            facts.noted += usize::from(!glyph.info.note.trim().is_empty());
            facts.off += usize::from(!glyph.export);
            facts.empty += usize::from(is_empty(glyph));
            for tag in glyph.info.tags.iter() {
                *facts.tags.entry(tag.to_string()).or_default() += 1;
            }
            if let Some(code) = status::status_of(&defs, glyph).map(|def| def.code)
                && let Some((_, count)) = facts.own.iter_mut().find(|(def, _)| def.code == code)
            {
                *count += 1;
            }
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
    /// It comes with the app; the name of one that a person added stays as it is.
    pub built_in: bool,
    /// How many people use it; 0 when nobody counted them.
    pub speakers: u32,
    pub all: Vec<u32>,
    pub lack: Vec<u32>,
    /// How many of them are not drawn: not in the font, or empty there.
    pub undrawn: usize,
}

impl Cover {
    /// The name in the language of `t`.
    pub fn called<'a>(&'a self, t: &'a Tongue) -> Cow<'a, str> {
        if self.built_in { t.name(&self.name) } else { Cow::Borrowed(&self.name) }
    }
}

/// The language of a key without its script, region and variant: `latin/sw-KE` is `sw`.
fn language_of(key: &str) -> &str {
    plain_id(key.split_once('/').map_or(key, |(_, id)| id))
}

fn cover(doc: &Doc, language: &Entry, drawn: &HashSet<u32>) -> Cover {
    let writes = |c: &u32| char::from_u32(*c).is_some_and(|c| !c.is_whitespace() && !c.is_control());
    let all: Vec<u32> = language.characters.iter().copied().filter(writes).collect();
    let lack = all.iter().copied().filter(|c| char::from_u32(*c).is_none_or(|c| doc.letter(c).is_none())).collect();
    let there = |c: u32| char::from_u32(c).is_some_and(|c| doc.letter(c).is_some());
    let undrawn = all.iter().filter(|c| !drawn.contains(c) && !(blank(**c) && there(**c))).count();
    Cover { key: key_of(language), name: language.name.clone(), built_in: language.built_in, speakers: language.speakers, all, lack, undrawn }
}

/// The code points of the letters with something in them. A new font has letters, all of them empty.
pub fn drawn_in(font: &Font) -> HashSet<u32> {
    font.glyphs.iter().filter(|g| is_drawn(g)).flat_map(|g| g.unicodes.iter().copied()).collect()
}

/// What the font has of each of `languages`, in their order.
pub fn covers_of(doc: &Doc, languages: &[Entry], drawn: &HashSet<u32>) -> Vec<Cover> {
    languages.iter().map(|l| cover(doc, l, drawn)).collect()
}

/// What the font has of a set of letters.
#[derive(Clone, Debug, PartialEq)]
pub struct SetCover {
    pub id: String,
    pub name: String,
    pub all: usize,
    /// How many are in the font, and how many of these are drawn. In a font that is not made for the script of the set,
    /// the drawn ones are those of its script.
    pub has: usize,
    pub drawn: usize,
    /// It shows in the left pane.
    pub usual: bool,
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
/// By name alone the eight places would go to the first of the alphabet: hundreds of languages need only the letters a
/// to z. The full list, which goes by speakers too but not by what is drawn, is [`crate::places::shared::language_list`].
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
    /// The set fills itself by these.
    pub rules: Option<RuleTree>,
    /// It holds other sets, and `names` has the letters of its lists.
    pub folder: bool,
}

/// Where `path` is after one set or folder of `old` got another name, which leaves every set at its place in the list;
/// `None` when anything else happened.
pub fn renamed(old: &[OwnSet], new: &[OwnSet], path: &[String]) -> Option<Vec<String>> {
    if old.len() != new.len() {
        return None;
    }
    let (from, to) = old.iter().zip(new).find(|(a, b)| a.path != b.path).map(|(a, b)| (&a.path, &b.path))?;
    let last = from.len().checked_sub(1)?;
    if to.len() != from.len() || to.get(..last) != from.get(..last) {
        return None;
    }
    let after = |p: &[String]| match p.strip_prefix(from.as_slice()) {
        Some(rest) => to.iter().chain(rest).cloned().collect(),
        None => p.to_vec(),
    };
    old.iter().zip(new).all(|(a, b)| after(&a.path) == b.path).then(|| after(path))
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
            Filter::List { name, glyphs } => out.push(OwnSet { name: name.clone(), path: here, names: glyphs.clone(), rules: None, folder: false }),
            Filter::Folder { name, children } => {
                let at = out.len();
                out.push(OwnSet { name: name.clone(), path: here.clone(), names: Vec::new(), rules: None, folder: true });
                own_sets(children, given, &here, depth + 1, out);
                let mut seen = HashSet::new();
                let under = out.iter().skip(at + 1).flat_map(|o| &o.names).filter(|n| seen.insert((*n).clone())).cloned().collect();
                if let Some(folder) = out.get_mut(at) {
                    folder.names = under;
                }
            }
            Filter::Smart { name, rules } => {
                out.push(OwnSet { name: name.clone(), path: here, names: Vec::new(), rules: Some(rules.clone()), folder: false })
            }
        }
    }
}

/// The person's own sets on this computer. One that fills itself comes without its letters.
fn all_on_computer(session: &Session) -> Vec<OwnSet> {
    let stored = session.settings().reserved::<Vec<Filter>>(Reserved::Filters).ok().flatten().unwrap_or_default();
    let mut out = Vec::new();
    own_sets(&stored, &default_filters(), &["filters".to_string()], 0, &mut out);
    out
}

/// The sets kept in the font.
fn in_font(font: &Font) -> Vec<OwnSet> {
    let mut out = Vec::new();
    own_sets(&font_filters(font), &[], &[FONT_FILTERS.to_string()], 0, &mut out);
    out
}

/// Every own set, the font's first, those that fill themselves without their letters. One on this computer stands back for one of the font with the same name.
pub fn own_of(session: &Session, font: &Font) -> Vec<OwnSet> {
    let mut own = in_font(font);
    let (_, shown) = stand_back(&own, all_on_computer(session));
    own.extend(shown);
    own
}

/// The sets of the computer that stand back for those of the font, and those that show: a list stands back for a set of
/// the font with its name, a list or a folder.
fn stand_back(font: &[OwnSet], computer: Vec<OwnSet>) -> (Vec<OwnSet>, Vec<OwnSet>) {
    let named: HashSet<&str> = font.iter().map(|o| o.name.as_str()).collect();
    computer.into_iter().partition(|o| !o.folder && named.contains(o.name.as_str()))
}

/// Whether a rule of the tree, whose depth its reader caps, asks for letters that blend: that takes a look at every letter.
fn asks_blend(tree: &RuleTree) -> bool {
    tree.rules.iter().any(|node| match node {
        RuleNode::Rule(rule) => match &rule.value {
            RuleValue::Text(text) if rule.property == Property::Custom => text.contains("ompatible"),
            _ => rule.property == Property::MasterCompatible,
        },
        RuleNode::Group(group) => asks_blend(group),
    })
}

/// The letters `rules` find; why not when a rule can't be read as it stands.
pub(super) fn found_by(cx: &mut PlaceCx<'_>, rules: &RuleTree) -> Result<Vec<String>, String> {
    let asked = json!({ "rules": rules.to_json(), "knownCompatibility": !asks_blend(rules) });
    let found = cx.query("fontView.queryGlyphs", &asked)?;
    Ok(found.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect())
}

/// The font's letters without a character that it calls otherwise than the glyph data, by the glyph data's names:
/// `uni0648.fina` is `waw-ar.fina`.
fn other_names(font: &Font, data: &GlyphData) -> HashMap<String, Arc<str>> {
    let mut out = HashMap::new();
    for glyph in font.glyphs.iter().filter(|g| g.unicodes.is_empty()) {
        if let Some(nice) = data.canonical_name(&glyph.name).filter(|n| *n != glyph.name && font.glyph(n).is_none()) {
            out.entry(nice).or_insert_with(|| glyph.name.as_str().into());
        }
    }
    out
}

/// What the font calls the letter `name` of the glyph data. An opened font may have every letter under a name of its own,
/// so a letter with a character goes by that.
fn called(doc: &Doc, data: &GlyphData, others: &HashMap<String, Arc<str>>, name: &str) -> Option<Arc<str>> {
    if let Some(glyph) = doc.font.glyph(name) {
        return Some(glyph.name.as_str().into());
    }
    let code = data.lookup(name, &[]).unicode.map(|u| u.value);
    let by_code = code.and_then(char::from_u32).and_then(|c| doc.letter(c)).cloned();
    by_code.or_else(|| others.get(name).cloned()).or_else(|| {
        // The dots of a letter have no character. An exported font has them by their production names, or without the
        // hyphen: `dotbelowar`.
        let exported = [data.lookup(name, &[]).production_name.value, name.replace('-', "")];
        let there = exported.iter().filter_map(|n| doc.font.glyph(n)).find(|g| g.unicodes.is_empty());
        there.map(|g| g.name.as_str().into())
    })
}

/// What a font calls its letters and does with them.
struct Own<'k> {
    called: &'k HashMap<String, Arc<str>>,
    names: &'k Names,
    splits: &'k HashMap<u32, Split>,
}

/// What the glyph data and the rules of the font say about a letter the font lacks, by its name and, where that is known,
/// its character.
fn look(doc: &Doc, data: &GlyphData, own: &Own<'_>, name: &str, code: Option<u32>) -> Option<Rc<Wish>> {
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return None;
    }
    // A name of the font's own kind says the same as that of the glyph data, and so does any name of a letter that joins.
    let joins = |nice: &str| data.lookup(nice, &[]).unicode.is_some_and(|u| !joined_letters::forms(u.value).is_empty());
    let same = |nice: &String| own.names.name(data, nice) == name || joins(nice);
    let nice = data.canonical_name(name).filter(same).unwrap_or_else(|| name.to_string());
    let info = data.lookup(&nice, code.as_slice());
    let code = code.or(info.unicode.as_ref().map(|u| u.value));
    let split = code.and_then(|c| own.splits.get(&c));
    // Only names Add Glyphs can read in a recipe.
    let plain = |n: &str| n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    let (mut parts, mut away): (Vec<Arc<str>>, Vec<Arc<str>>) = (Vec::new(), Vec::new());
    let mut renamed: bool;
    let dotted = || {
        let (base, form) = data.split_suffix(&nice);
        joined_letters::parts(data.lookup(base, &[]).unicode?.value, form)
    };
    if let Some(split) = split {
        // The parts are glyphs of the font, whatever they are called.
        if split.parts.iter().chain([&split.name]).all(|n| plain(n)) {
            parts.clone_from(&split.parts);
            away.extend(parts.iter().filter(|n| doc.font.glyph(n).is_none()).cloned());
        }
        renamed = true;
    } else {
        let listed = dotted();
        renamed = listed.is_some();
        let each = listed.unwrap_or_else(|| ready_letters::parts(&doc.font, data, &nice).into_iter().map(|part| vec![part]).collect());
        for names in each {
            let there = names.iter().find_map(|part| Some((part, called(doc, data, own.called, part).filter(|n| **n == **part || plain(n))?)));
            if let Some((part, there)) = there {
                renamed |= *there != **part;
                parts.push(there);
            } else if let Some(part) = names.first() {
                let there: Arc<str> = own.names.name(data, part).into();
                renamed |= *there != **part;
                away.push(Arc::clone(&there));
                parts.push(there);
            }
        }
    }
    let name: Arc<str> = split.map_or_else(|| own.names.name(data, &nice).into(), |s| Arc::clone(&s.name));
    let its_own = *name != *nice;
    renamed |= its_own;
    let by_rule = split.is_some() && code.is_some_and(|c| !joined_letters::forms(c).is_empty());
    let composed = parts.len() > 1;
    let kind = match (info.category.as_ref().map(|c| c.value), info.case.as_ref().map(|c| c.value)) {
        (Some(Category::Letter), Some(Case::Upper)) if composed => Kind::UpperAccented,
        (Some(Category::Letter), Some(Case::Upper)) => Kind::Upper,
        (Some(Category::Letter), Some(Case::Lower)) if composed => Kind::LowerAccented,
        (Some(Category::Letter), Some(Case::Lower)) => Kind::Lower,
        (Some(Category::Letter), _) => Kind::Letter,
        (Some(Category::Mark), _) => Kind::Mark,
        (Some(Category::Number), _) => Kind::Figure,
        (Some(Category::Punctuation), _) => Kind::Punctuation,
        (Some(Category::Symbol), _) => Kind::Symbol,
        (Some(Category::Separator | Category::Space), _) => separator(code),
        _ => Kind::Other,
    };
    let made = !parts.is_empty() && away.is_empty();
    Some(Rc::new(Wish { name, code, kind, parts, away, made, renamed, own: its_own, by_rule, known: info.found.is_some() }))
}

/// The letters with a side that no longer agrees with what it follows, in any weight.
fn stale_in(cx: &mut PlaceCx<'_>) -> HashSet<Arc<str>> {
    let listed = cx.query("spacing.listOutOfSyncMetrics", &json!({})).unwrap_or_default();
    let findings = listed.get("findings").and_then(Value::as_array).into_iter().flatten();
    let out = findings.filter(|f| f.get("problem").and_then(Value::as_str) == Some("outOfSync"));
    out.filter_map(|f| f.get("glyph").and_then(Value::as_str)).map(Arc::from).collect()
}

/// What Glyphs keeps of the font.
#[derive(Default)]
pub struct Known {
    font: Option<Arc<Font>>,
    order: Option<Rc<Order>>,
    /// The languages there are. The person can add some, so they may change while the font does not.
    sets: Option<Arc<Vec<Entry>>>,
    data: Option<Arc<GlyphData>>,
    /// The code points that are drawn, and the letters without one that are.
    drawn: HashSet<u32>,
    drawn_names: HashSet<Arc<str>>,
    /// [`other_names`] of the font, and the same with the forms its rules give under any name.
    others: HashMap<String, Arc<str>>,
    called: HashMap<String, Arc<str>>,
    /// How the font names its letters, and which of those it lacks its rules take apart, as of these features.
    letter_names: Names,
    splits: HashMap<u32, Split>,
    features: Option<Arc<Features>>,
    forms: Forms,
    ready: Ready,
    /// What the font has of each ready-made set, in the order of [`Known::ready_sets`].
    pub sets_have: Rc<Vec<SetCover>>,
    /// The languages shown, by their keys. The last one is a `guest` when it only shows because the grid does.
    followed: Vec<String>,
    guest: bool,
    codes: HashMap<u32, Option<Rc<Wish>>>,
    names: HashMap<String, Option<Rc<Wish>>>,
    every: Option<Rc<Vec<Cover>>>,
    suggested: Option<Rc<Vec<String>>>,
    pub facts: Rc<Facts>,
    pub covers: Rc<Vec<Cover>>,
    /// The letters the followed languages lack, each once.
    pub missing: Rc<Vec<Rc<Wish>>>,
    pub own: Rc<Vec<OwnSet>>,
    /// How many letters of each own set are drawn.
    pub own_drawn: Rc<Vec<usize>>,
    /// The letters with a side that no longer agrees with what it follows.
    pub stale: Rc<HashSet<Arc<str>>>,
    /// The font they were looked up in.
    linked: Option<Arc<Font>>,
    /// The letters whose masters don't match, and the font of which all were compared.
    pub unmatched: Rc<HashSet<Arc<str>>>,
    compared: Option<Arc<Font>>,
    /// The letters Checks found a fault in, of those the font has; `None` before the first look. And what that was read from.
    pub issues: Option<Rc<HashSet<Arc<str>>>>,
    noted: Option<Rc<HashSet<Arc<str>>>>,
    noted_in: Option<Arc<Font>>,
    /// A look of Checks is under way.
    pub checking: bool,
    /// What the rules of the own sets found, and in which font.
    filled: Vec<(RuleTree, Vec<String>)>,
    filled_in: Option<Arc<Font>>,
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
            let unnamed = doc.font.glyphs.iter().filter(|g| g.unicodes.is_empty() && is_drawn(g));
            let names: HashSet<Arc<str>> = unnamed.map(|g| g.name.as_str().into()).collect();
            other = self.drawn != drawn || self.drawn_names != names;
            self.drawn = drawn;
            self.drawn_names = names;
        }
        let data = cx.old_window().session.glyph_data().ok();
        let new_data = self.data.as_ref().map(Arc::as_ptr) != data.as_ref().map(Arc::as_ptr);
        self.data = data;
        if new_data {
            self.forms.forget();
        }
        let mut names_changed = false;
        if new_data || !self.order.as_ref().is_some_and(|o| Rc::ptr_eq(o, &doc.order)) {
            other = true;
            names_changed = true;
            self.others = self.data.as_ref().map(|data| other_names(&doc.font, data)).unwrap_or_default();
            self.order = Some(Rc::clone(&doc.order));
            self.letter_names = self.data.as_ref().map(|data| Names::of(&doc.font, data)).unwrap_or_default();
        }
        if names_changed || !self.features.as_ref().is_some_and(|f| Arc::ptr_eq(f, &doc.font.features)) {
            self.features = Some(Arc::clone(&doc.font.features));
            let found = self.data.clone().map(|data| splits(cx, &doc.font, &data)).unwrap_or_default();
            names_changed |= self.splits != found;
            self.splits = found;
        }
        let sets = cx.old_window().session.languages().ok();
        if self.sets.as_ref().map(Arc::as_ptr) != sets.as_ref().map(Arc::as_ptr) {
            other = true;
            self.sets = sets.clone();
            self.forms.forget();
        }
        if self.ask_forms(cx, &doc) || names_changed {
            other = true;
            self.called = self.others.clone();
            self.called.extend(self.forms.whole(&doc.font).map(|(name, glyph)| (name.clone(), Arc::clone(glyph))));
            // Which parts a letter is made of depends on the letters there are.
            self.codes.clear();
            self.names.clear();
        }
        if other {
            self.every = None;
            self.suggested = None;
            let listing = cx.language_list();
            self.cover_sets(&doc, listing.scripts());
            self.count_own(&doc);
        }
        let mut followed = match chosen {
            Some(chosen) => chosen.to_vec(),
            None => self.suggestions(cx).to_vec(),
        };
        let guest = shown.filter(|shown| !followed.iter().any(|f| f == shown));
        followed.truncate(MAX_FOLLOWED);
        followed.extend(guest.map(str::to_string));
        if !other && self.followed == followed && self.guest == guest.is_some() {
            return;
        }
        self.followed = followed;
        self.guest = guest.is_some();
        let find = |key: &String| sets.iter().flat_map(|l| l.iter()).find(|l| key_of(l) == *key).map(|l| cover(&doc, l, &self.drawn));
        let covers: Vec<Cover> = self.followed.iter().filter_map(find).collect();
        let mut seen = HashSet::new();
        let lack: Vec<u32> = covers
            .iter()
            .filter(|c| guest != Some(c.key.as_str()))
            .flat_map(|c| c.lack.iter().copied())
            .filter(|c| seen.insert(*c))
            .take(MAX_WISHES)
            .collect();
        let missing: Vec<Rc<Wish>> = lack.into_iter().filter_map(|c| self.wish(cx, c)).filter(|w| doc.font.glyph(&w.name).is_none()).collect();
        self.covers = Rc::new(covers);
        self.missing = Rc::new(missing);
        self.epoch += 1;
    }

    /// Asks the font's rules for the joined forms it has under names of its own, once for each state of its letters and its
    /// features. Returns whether what is known of them changed.
    fn ask_forms(&mut self, cx: &mut PlaceCx<'_>, doc: &Doc) -> bool {
        let Some(data) = self.data.clone() else { return false };
        if !self.forms.is_of(doc) {
            let listing = cx.language_list();
            let sets = self.ready_sets();
            let mut seen = HashSet::new();
            let mut lacks: Vec<&str> = Vec::new();
            for set in sets.iter().filter(|s| s.joined && listing.scripts().contains(&s.script)) {
                let names = set.letters.iter().filter(|l| l.code.is_none()).map(|l| l.name.as_str());
                lacks.extend(names.filter(|n| called(doc, &data, &self.others, n).is_none() && seen.insert(*n)));
            }
            self.forms.begin(doc, &data, &lacks);
        }
        self.forms.ask(cx, doc)
    }

    /// Whether the joined forms the font has are still being looked up.
    pub fn is_asking(&self) -> bool {
        self.forms.is_asking()
    }

    /// Looks up which letters are out of step, when the font is another than last time.
    pub fn check_links(&mut self, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        if self.linked.as_ref().is_some_and(|f| Arc::ptr_eq(f, &font)) {
            return;
        }
        self.linked = Some(font);
        let stale = stale_in(cx);
        if *self.stale != stale {
            self.stale = Rc::new(stale);
            self.epoch += 1;
        }
    }

    /// Compares the masters of the letters that changed, a part of them in each pass; the answer changes once all are done.
    /// Returns whether some still wait.
    pub fn check_masters(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let font = Arc::clone(&cx.view.doc.font);
        if self.compared.as_ref().is_some_and(|f| Arc::ptr_eq(f, &font)) {
            return false;
        }
        let session = &mut cx.old_window().session;
        let mut unmatched: HashSet<Arc<str>> = HashSet::new();
        if font.masters.len() > 1 && session.compat_indicators() {
            if session.check_some_compat(&[], true, WORK_PER_PASS) {
                return true;
            }
            unmatched = session.known_unmatched().into_iter().map(Arc::from).collect();
        }
        self.compared = Some(font);
        if *self.unmatched != unmatched {
            self.unmatched = Rc::new(unmatched);
            self.epoch += 1;
        }
        false
    }

    /// Takes over what Checks found last.
    pub fn check_issues(&mut self, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        let doc = cx.view.doc.id;
        let noted = cx.noted();
        let (now, checking) = (noted.of(doc).cloned(), noted.looking(doc));
        let same =
            now.as_ref().map(Rc::as_ptr) == self.noted.as_ref().map(Rc::as_ptr) && self.noted_in.as_ref().is_some_and(|f| Arc::ptr_eq(f, &font));
        if same && checking == self.checking {
            return;
        }
        let there: Option<HashSet<Arc<str>>> = now.as_ref().map(|names| names.iter().filter(|name| font.glyph(name).is_some()).cloned().collect());
        self.noted = now;
        self.noted_in = Some(font);
        let there = there.map(Rc::new);
        // Most changes of a font leave the answer as it is, and then the grid stays as it lies.
        if checking != self.checking || there != self.issues {
            self.checking = checking;
            self.issues = there;
            self.epoch += 1;
        }
    }

    /// The ready-made sets.
    pub fn ready_sets(&mut self) -> Rc<Vec<ReadySet>> {
        self.data.as_ref().map(|data| self.ready.sets(data)).unwrap_or_default()
    }

    /// The font's letter for one of a set: by its character, else by its name, else the form its rules give.
    fn there(&self, doc: &Doc, letter: &Letter) -> Option<Arc<str>> {
        let by_code = letter.code.and_then(char::from_u32).and_then(|c| doc.letter(c)).cloned();
        let by_name = || doc.font.glyph(&letter.name).map(|g| g.name.as_str().into());
        by_code.or_else(by_name).or_else(|| self.others.get(&letter.name).cloned()).or_else(|| self.forms.get(&doc.font, &letter.name))
    }

    /// Counts what the font has of each ready-made set. At the top stand those the fonts of its `scripts` begin with, and
    /// those it has half of. The figures and signs of a set say nothing about a font of another script, so of such a set
    /// only the letters of its script count.
    fn cover_sets(&mut self, doc: &Doc, scripts: &HashSet<String>) {
        let mut top = 0;
        let mut covers = Vec::new();
        for set in self.ready_sets().iter() {
            let letters: Vec<&Letter> = set.letters.iter().filter(|l| !self.forms.is_spare(&l.name)).collect();
            let of_script = |l: &Letter| l.code.is_none_or(|c| !set.shared.contains(&c));
            let own = letters.iter().filter(|l| of_script(l)).count();
            let every = set.is_signs() || own == 0 || scripts.contains(&set.script);
            let (mut has, mut counted, mut drawn) = (0, 0, 0);
            for letter in &letters {
                let Some(name) = self.there(doc, letter) else { continue };
                has += 1;
                if every || of_script(letter) {
                    counted += 1;
                    drawn += usize::from(doc.font.glyph(&name).is_some_and(|g| stands(g)));
                }
            }
            let of = if every { letters.len() } else { own };
            let begun = !set.is_plain() && counted * 2 >= of;
            let usual = top < MAX_SETS && (begun || (set.default && scripts.contains(&set.script)));
            top += usize::from(usual);
            covers.push(SetCover { id: set.id.clone(), name: set.name.clone(), all: letters.len(), has, drawn, usual });
        }
        self.sets_have = Rc::new(covers);
    }

    fn count_own(&mut self, doc: &Doc) {
        let Some(data) = self.data.clone() else { return };
        let drawn = |name: &String| called(doc, &data, &self.called, name).and_then(|n| doc.font.glyph(&n)).is_some_and(|g| stands(g));
        self.own_drawn = Rc::new(self.own.iter().map(|own| own.names.iter().filter(|n| drawn(n)).count()).collect());
    }

    /// Whether the font may keep other sets than the ones read.
    pub fn own_is_old(&self, cx: &PlaceCx<'_>) -> bool {
        !self.info.as_ref().is_some_and(|info| Arc::ptr_eq(info, &cx.view.doc.font.info))
    }

    /// Whether the letters may have changed since the sets that fill themselves were filled.
    pub fn own_is_stale(&self, cx: &PlaceCx<'_>) -> bool {
        self.own.iter().any(|o| o.rules.is_some()) && !self.filled_in.as_ref().is_some_and(|f| Arc::ptr_eq(f, &cx.view.doc.font))
    }

    /// Gives the sets that fill themselves their letters. A set whose rules can't be read stays empty.
    fn fill(&mut self, own: &mut [OwnSet], cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        if !self.filled_in.as_ref().is_some_and(|f| Arc::ptr_eq(f, &font)) {
            self.filled.clear();
            self.filled_in = Some(font);
        }
        for set in own {
            let Some(rules) = &set.rules else { continue };
            if let Some((_, names)) = self.filled.iter().find(|(r, _)| r == rules) {
                set.names.clone_from(names);
                continue;
            }
            set.names = found_by(cx, rules).unwrap_or_default();
            self.filled.push((rules.clone(), set.names.clone()));
        }
    }

    /// Reads the own sets again, the font's first. The ones on this computer are in the settings, so they change without
    /// the font.
    pub fn read_own(&mut self, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        let stored = cx.old_window().session.settings().reserved::<Vec<Filter>>(Reserved::Filters).ok().flatten().unwrap_or_default();
        let mut own = in_font(&font);
        let computer = all_on_computer(&cx.old_window().session);
        let (hidden, shown) = stand_back(&own, computer);
        own.extend(shown);
        self.fill(&mut own, cx);
        self.hidden = hidden;
        self.taken = stored.iter().chain(&default_filters()).map(|f| f.name().to_string()).collect();
        self.info = Some(Arc::clone(&font.info));
        if *self.own != own {
            self.own = Rc::new(own);
            self.epoch += 1;
            let doc = Rc::clone(&cx.view.doc);
            self.count_own(&doc);
        }
    }

    /// The commands that move the own set at `path` to the other shelf, and its path there. Into the font it is copied:
    /// the computer's stands back, so an undo loses nothing. Out of it, it becomes a set of this computer, unless the
    /// one that stood back is the same.
    pub fn moved(&self, path: &[String]) -> Option<(Value, Vec<String>)> {
        self.own.iter().find(|o| o.path == path).map(|own| self.moved_set(own))
    }

    /// [`Known::moved`] for the set at the path of `own` with the name and the rules `own` has.
    pub(super) fn moved_set(&self, own: &OwnSet) -> (Value, Vec<String>) {
        let path = own.path.as_slice();
        let add = |name: &str, more: Value| {
            let (command, mut params) = match &own.rules {
                Some(rules) => ("fontView.addSmartFilter", json!({ "name": name, "rules": rules.to_json() })),
                None => ("fontView.addListFilter", json!({ "name": name, "glyphs": own.names })),
            };
            if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
                params.extend(more);
            }
            json!({ "command": command, "params": params })
        };
        if shelf_of(path) == Shelf::Computer {
            let steps = json!([add(&own.name, json!({ "folder": FONT_FILTERS }))]);
            return (steps, vec![FONT_FILTERS.to_string(), own.name.clone()]);
        }
        let remove = json!({ "command": "fontView.removeFilter", "params": { "filter": path_value(path) } });
        if let Some(same) =
            self.hidden.iter().find(|h| !h.folder && h.name == own.name && h.rules == own.rules && (own.rules.is_some() || h.names == own.names))
        {
            return (json!([remove]), same.path.clone());
        }
        let name = unique_name(&self.taken, &own.name);
        (json!([add(&name, json!({})), remove]), vec!["filters".to_string(), name])
    }

    /// What the glyph data and the font say about the letter `name`.
    fn look(&self, doc: &Doc, name: &str, code: Option<u32>) -> Option<Rc<Wish>> {
        let own = Own { called: &self.called, names: &self.letter_names, splits: &self.splits };
        look(doc, self.data.as_ref()?, &own, name, code)
    }

    /// `wishes`, each letter that joins with the forms it takes in a word behind it. Those the font has are left out, and
    /// those of a letter its rules take apart: nothing would lead to them.
    pub fn with_forms(&mut self, cx: &PlaceCx<'_>, wishes: Vec<Rc<Wish>>) -> Vec<Rc<Wish>> {
        let Some(data) = self.data.clone() else { return wishes };
        let doc = Rc::clone(&cx.view.doc);
        let mut names: HashSet<Arc<str>> = wishes.iter().map(|w| Arc::clone(&w.name)).collect();
        let mut out = Vec::with_capacity(wishes.len());
        for wish in wishes {
            let code = wish.code.filter(|_| !wish.by_rule);
            out.push(wish);
            let Some(code) = code else { continue };
            for form in joined_letters::forms(code) {
                let nice = format!("{}.{form}", data.nice_name(code));
                if called(&doc, &data, &self.called, &nice).is_some() {
                    continue;
                }
                let form = self.wish_named(cx, &nice).filter(|w| doc.font.glyph(&w.name).is_none());
                out.extend(form.filter(|w| names.insert(Arc::clone(&w.name))));
            }
        }
        out
    }

    /// What comes out when `wishes` are added: each with its joined forms, and with the marks it is built from when the font
    /// lacks only these.
    pub fn plan_of(&mut self, cx: &PlaceCx<'_>, wishes: Vec<Rc<Wish>>) -> Plan {
        let mut names: HashSet<Arc<str>> = HashSet::new();
        let mut all: Vec<Rc<Wish>> = Vec::with_capacity(wishes.len());
        for wish in wishes {
            let marks: Option<Vec<Rc<Wish>>> =
                wish.away.iter().map(|part| self.wish_named(cx, part).filter(|part| part.kind == Kind::Mark)).collect();
            all.extend(marks.unwrap_or_default().into_iter().chain([wish]).filter(|wish| names.insert(Arc::clone(&wish.name))));
        }
        Plan::of(self.with_forms(cx, all))
    }

    /// The letter for a code point the font lacks.
    pub fn wish(&mut self, cx: &PlaceCx<'_>, code: u32) -> Option<Rc<Wish>> {
        if let Some(kept) = self.codes.get(&code) {
            return kept.clone();
        }
        let nice = self.data.as_ref().map(|data| data.nice_name(code));
        let wish = nice.and_then(|nice| self.look(&cx.view.doc, &nice, Some(code)));
        self.codes.insert(code, wish.clone());
        wish
    }

    /// The letter for a name the font lacks.
    pub fn wish_named(&mut self, cx: &PlaceCx<'_>, name: &str) -> Option<Rc<Wish>> {
        if let Some(kept) = self.names.get(name) {
            return kept.clone();
        }
        let wish = self.look(&cx.view.doc, name, None);
        self.names.insert(name.to_string(), wish.clone());
        wish
    }

    /// For the joined name of a standard ligature that the font lacks: the letter that stands for it, built from the same
    /// letters, and the one of that name.
    pub fn standard(&mut self, cx: &PlaceCx<'_>, name: &str) -> Option<[Rc<Wish>; 2]> {
        let (_, sign) = STANDARD.iter().find(|(joined, _)| *joined == name)?;
        let joined = self.wish_named(cx, name)?;
        let letter = self.wish(cx, u32::from(*sign)).filter(|w| cx.view.doc.letter(*sign).is_none() && cx.view.doc.font.glyph(&w.name).is_none())?;
        let built = Wish { parts: joined.parts.clone(), away: joined.away.clone(), made: joined.made, renamed: true, ..Wish::clone(&letter) };
        Some([Rc::new(built), joined])
    }

    /// What the font has of every language there is, in the order of `Session::languages`.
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

    /// The languages one follows, by their keys.
    pub fn followed(&self) -> &[String] {
        let all = self.followed.len();
        self.followed.get(..all.saturating_sub(usize::from(self.guest))).unwrap_or_default()
    }

    /// The names of the languages one follows.
    pub fn followed_names(&self, t: &Tongue) -> String {
        let followed = self.followed();
        let names: Vec<_> = self.covers.iter().filter(|c| followed.contains(&c.key)).map(|c| c.called(t)).collect();
        names.join(", ")
    }

    /// The letters of a ready-made set, those the font lacks among them.
    pub fn letters_of_set(&mut self, cx: &PlaceCx<'_>, id: &str) -> Vec<Item> {
        let sets = self.ready_sets();
        let Some(set) = sets.iter().find(|s| s.id == id) else { return Vec::new() };
        let mut items = Vec::with_capacity(set.letters.len());
        for letter in &set.letters {
            if let Some(name) = self.there(&cx.view.doc, letter) {
                items.push(Item::Has(name));
            } else if !self.forms.is_spare(&letter.name) {
                let wish = if let Some(code) = letter.code { self.wish(cx, code) } else { self.wish_named(cx, &letter.name) };
                items.extend(wish.map(Item::Lacks));
            }
        }
        once_each(items)
    }

    /// The letters of a language, those the font lacks among them.
    pub fn letters_of_language(&mut self, cx: &PlaceCx<'_>, all: &[u32]) -> Vec<Item> {
        let doc = Rc::clone(&cx.view.doc);
        let mut items = Vec::with_capacity(all.len());
        for code in all.iter().take(MAX_LACKS) {
            if let Some(name) = char::from_u32(*code).and_then(|c| doc.letter(c)) {
                items.push(Item::Has(Arc::clone(name)));
            } else {
                items.extend(self.wish(cx, *code).filter(|w| doc.font.glyph(&w.name).is_none()).map(Item::Lacks));
            }
        }
        once_each(items)
    }

    /// Whether the set can still be shown: a language no longer followed and an own set taken away cannot.
    pub fn has(&self, set: &Set) -> bool {
        match set {
            Set::Own(path) => self.own.iter().any(|o| o.path == *path),
            Set::Language(key) => self.covers.iter().any(|c| c.key == *key),
            Set::Ready(id) => self.sets_have.iter().any(|s| s.id == *id),
            Set::Status(code) => self.facts.own.iter().any(|(def, _)| def.code == *code),
            _ => true,
        }
    }

    /// The letters of `show`, in sections.
    pub fn sections(&mut self, cx: &mut PlaceCx<'_>, show: &Showing, words: &GlyphsWords, kinds: &LetterWords) -> Vec<Section> {
        let doc = Rc::clone(&cx.view.doc);
        let mut out = self.listed(cx, &doc, show, words, kinds);
        if show.find.trim().is_empty() && !show.also.is_empty() {
            out = self.together(cx, &doc, show, out, words, kinds);
        }
        // What a search finds stands with the best first.
        if show.find.trim().is_empty() {
            out = sorted(missing_apart(out, show, words, kinds), &doc.font, show.sort, words);
        }
        out
    }

    /// `first`, the letters of the set that shows, with the other sets: those of one group add up, groups narrow.
    fn together(
        &mut self,
        cx: &mut PlaceCx<'_>,
        doc: &Doc,
        show: &Showing,
        first: Vec<Section>,
        words: &GlyphsWords,
        kinds: &LetterWords,
    ) -> Vec<Section> {
        let mut groups: Vec<(u8, Vec<Section>)> = vec![(show.set.group(), first)];
        for set in &show.also {
            let more = self.listed(cx, doc, &Showing { set: set.clone(), ..Showing::default() }, words, kinds);
            match groups.iter_mut().find(|(group, _)| *group == set.group()) {
                Some((_, there)) => there.extend(more),
                None => groups.push((set.group(), more)),
            }
        }
        let mut groups = groups.into_iter().map(|(_, sections)| sections);
        let mut out = groups.next().unwrap_or_default();
        let mut seen = HashSet::new();
        for section in &mut out {
            section.items.retain(|i| seen.insert(Arc::clone(i.name())));
        }
        for group in groups {
            let names: HashSet<Arc<str>> = group.iter().flat_map(|s| &s.items).map(|i| Arc::clone(i.name())).collect();
            for section in &mut out {
                section.items.retain(|i| names.contains(i.name()));
            }
        }
        cleaned(out, kinds)
    }

    fn listed(&mut self, cx: &mut PlaceCx<'_>, doc: &Doc, show: &Showing, words: &GlyphsWords, kinds: &LetterWords) -> Vec<Section> {
        let t = Arc::clone(&cx.app.tongue);
        let order = &doc.order;
        let has = |test: &dyn Fn(&glyphcraft_model::Glyph) -> bool| -> Vec<Item> {
            let entries = order.entries.iter().filter(|e| doc.font.glyph(&e.name).is_some_and(|g| test(g)));
            entries.map(|e| Item::Has(Arc::clone(&e.name))).collect()
        };
        let find = show.find.trim();
        if !find.is_empty() {
            let letters = |list: Vec<usize>| list.into_iter().filter_map(|i| order.entries.get(i)).map(|e| Item::Has(Arc::clone(&e.name))).collect();
            let mut out: Vec<Section> = kinds.finds(doc, find, FOUND).into_iter().map(|(title, list)| Section::new(title, letters(list))).collect();
            // A sign the font lacks stands there pale, so it can be added.
            let mut chars = find.chars();
            if let (Some(c), None) = (chars.next(), chars.next())
                && doc.letter(c).is_none()
                && let Some(wish) = self.wish(cx, u32::from(c)).filter(|w| doc.font.glyph(&w.name).is_none())
            {
                let mut items = vec![Item::Lacks(wish)];
                if !out.is_empty() {
                    items.extend(out.remove(0).items);
                }
                out.insert(0, Section::new(kinds.found.as_str(), items));
            }
            return out;
        }
        let one = |title: &str, items: Vec<Item>| vec![Section::new(if items.is_empty() { kinds.empty.as_str() } else { title }, items)];
        match &show.set {
            Set::All => self.by_kind(doc, show.beside, None, kinds),
            Set::Kind(kind) => self.by_kind(doc, false, Some(*kind), kinds),
            Set::Missing => {
                let lacks: Vec<Item> = self.missing.iter().cloned().map(Item::Lacks).collect();
                let title = if lacks.is_empty() { words.nothing_missing.as_str() } else { words.missing_group.as_str() };
                vec![Section::new(title, lacks)]
            }
            Set::Mark(mark) => one(cx.app.labels.label(*mark), has(&|g| mark_of(g.info.color.as_ref()) == Some(*mark))),
            Set::Noted => one(words.noted.as_str(), has(&|g| !g.info.note.trim().is_empty())),
            Set::Off => one(words.off.as_str(), has(&|g| !g.export)),
            Set::Empty => one(words.empty.as_str(), has(&is_empty)),
            Set::Stale => {
                let stale = Rc::clone(&self.stale);
                one(words.stale.as_str(), has(&|g| stale.contains(g.name.as_str())))
            }
            Set::Unmatched => {
                let unmatched = Rc::clone(&self.unmatched);
                one(words.unmatched.as_str(), has(&|g| unmatched.contains(g.name.as_str())))
            }
            Set::Issues => match &self.issues {
                Some(issues) => one(words.issues.as_str(), has(&|g| issues.contains(g.name.as_str()))),
                None if self.checking => vec![Section::new(words.checking.as_str(), Vec::new())],
                None => vec![Section::new(words.not_checked.as_str(), Vec::new())],
            },
            Set::Tag(tag) => one(tag, has(&|g| g.info.tags.iter().any(|t| t.as_str() == tag))),
            Set::Status(code) => {
                let defs = status::definitions(&doc.font);
                let name = defs.iter().find(|def| def.code == *code).map_or("", |def| def.name.as_str());
                one(name, has(&|g| status::status_of(&defs, g).is_some_and(|def| def.code == *code)))
            }
            Set::Changed => {
                let day = self.facts.day.clone().unwrap_or_default();
                let title = words.changed_on.fill(&[("day", kit::date(&cx.app.host, &day).as_str())]);
                one(&title, has(&|g| day_of(g.info.last_change.as_ref()) == Some(day.as_str())))
            }
            Set::Language(key) => {
                let Some(cover) = self.covers.iter().find(|c| c.key == *key).cloned() else { return one("", Vec::new()) };
                one(&cover.called(&t), self.letters_of_language(cx, &cover.all))
            }
            Set::Ready(id) => {
                let name = self.sets_have.iter().find(|s| s.id == *id).map(|s| s.name.clone()).unwrap_or_default();
                one(&t.name(&name), self.letters_of_set(cx, id))
            }
            Set::Own(path) => {
                let Some(own) = self.own.iter().find(|o| o.path == *path).cloned() else { return one("", Vec::new()) };
                let mut items = Vec::with_capacity(own.names.len());
                let data = self.data.clone();
                for name in own.names.iter().take(MAX_LACKS) {
                    match data.as_ref().and_then(|data| called(doc, data, &self.called, name)) {
                        Some(there) => items.push(Item::Has(there)),
                        None => items.extend(self.wish_named(cx, name).map(Item::Lacks)),
                    }
                }
                one(&own.name, once_each(items))
            }
            Set::Shown(shown) => {
                let there = shown.names.iter().filter(|n| doc.font.glyph(n).is_some());
                one(&t.message(&shown.title), there.map(|n| Item::Has(Arc::clone(n))).collect())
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

/// The sections counted anew, without the empty ones.
fn cleaned(sections: Vec<Section>, kinds: &LetterWords) -> Vec<Section> {
    let mut out: Vec<Section> = sections.into_iter().filter(|s| !s.items.is_empty()).map(|s| Section::new(s.title, s.items)).collect();
    if out.is_empty() {
        out.push(Section::new(kinds.nothing.as_str(), Vec::new()));
    }
    out
}

/// The letters the font lacks in a group of their own: before those it has where one language or set shows, else after
/// the last section. One that was asked not to show them has none.
fn missing_apart(sections: Vec<Section>, show: &Showing, words: &GlyphsWords, kinds: &LetterWords) -> Vec<Section> {
    let alone = show.also.is_empty();
    let listed = alone && matches!(show.set, Set::Language(_) | Set::Ready(_) | Set::Own(_));
    if show.set == Set::Missing && alone {
        return sections;
    }
    let mut lacks = Vec::new();
    let mut there = Vec::with_capacity(sections.len());
    for section in sections {
        let (has, lacking): (Vec<Item>, Vec<Item>) = section.items.into_iter().partition(|i| matches!(i, Item::Has(_)));
        lacks.extend(lacking);
        if !has.is_empty() {
            there.push(Section::new(section.title, has));
        }
    }
    let lacks = if show.hide_missing { Vec::new() } else { once_each(lacks) };
    let mut out = Vec::with_capacity(there.len() + 1);
    if listed {
        let has: Vec<Item> = there.into_iter().flat_map(|s| s.items).collect();
        if !lacks.is_empty() {
            out.push(Section::new(words.missing_group.as_str(), lacks));
        }
        if !has.is_empty() {
            out.push(Section::new(words.present.as_str(), has));
        }
    } else {
        out = there;
        if !lacks.is_empty() {
            out.push(Section::new(words.missing_group.as_str(), lacks));
        }
    }
    if out.is_empty() {
        out.push(Section::new(kinds.empty.as_str(), Vec::new()));
    }
    out
}

/// The letters in another order than by kind: one list of those the font has. The missing ones keep their group and its place.
fn sorted(sections: Vec<Section>, font: &Font, sort: Sort, words: &GlyphsWords) -> Vec<Section> {
    if sort == Sort::Alphabet {
        return sections;
    }
    let lacking = |s: &Section| s.has == 0 && !s.items.is_empty();
    let first = sections.first().is_some_and(lacking);
    let (mut lacks, mut has): (Vec<Section>, Vec<Section>) = sections.into_iter().partition(lacking);
    if has.len() > 1 {
        has = vec![Section::new(words.title.as_str(), once_each(has.into_iter().flat_map(|s| s.items).collect()))];
    }
    let code = |i: &Item| match i {
        Item::Has(name) => font.glyph(name).and_then(|g| g.unicodes.first().copied()),
        Item::Lacks(wish) => wish.code,
    };
    let mut at: HashMap<&str, usize> = HashMap::new();
    if sort == Sort::Font {
        // The order of an export, which begins with .notdef whatever the font says. A TrueType font made with TrueType Keep GlyphOrder
        // has `space` second as well.
        let glyphs = font.glyphs.as_arcs();
        at.extend(glyph_order(font).into_iter().filter_map(|i| glyphs.get(i)).zip(1..).map(|(g, place)| (g.name.as_str(), place)));
        at.insert(".notdef", 0);
    }
    for section in lacks.iter_mut().chain(&mut has) {
        match sort {
            Sort::Alphabet => {}
            Sort::Unicode => section.items.sort_by_cached_key(|i| code(i).unwrap_or(u32::MAX)),
            Sort::Name => section.items.sort_by(|a, b| a.name().cmp(b.name())),
            Sort::Font => section.items.sort_by_cached_key(|i| at.get(&**i.name()).copied().unwrap_or(usize::MAX)),
        }
    }
    let (mut out, rest) = if first { (lacks, has) } else { (has, lacks) };
    out.extend(rest);
    out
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
