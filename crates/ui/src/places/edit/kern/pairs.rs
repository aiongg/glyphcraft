//! The list of pairs: the common ones or every one the font has, in the order asked for, or those a few typed letters
//! ask for.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::cmd::pair_list::{PairListRow, char_map, row_pair};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position, Side as Stored, facing};

use super::near::Near;
use super::reading::{self, Reading, Script, joined, leader, plain, to_left};
use super::values::{Pair, group_side};
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::shared::order::{Flow, Order};
use crate::places::shared::scripts::main_of;
use crate::places::shared::store::{View, WeightKey};

/// Pairs of Latin letters in the order one meets them.
const COMMON: &str = "AV AT AW AY Av Aw Ay FA LT LV LY PA RT RV RW RY TA Ta Te To Tr Tu Tw Ty VA Va Ve Vo Vu WA Wa We \
    Wo YA Ya Ye Yo Yu Yp av aw ay ev ew ey ov ow oy ox rv ra ro re rg va ve vo wa we wo ya ye yo ka ke ko fa fe fo ff fi \
    ft tt ty AC AG AO AQ CA DA DV DY OA OV OX OY KO KC XO LO P. T. V. W. Y. r. v. w. y. f. L\u{2019} A\u{2019} \
    \u{2019}s \u{201C}A f\u{201D} T- -T V- Y- 17 11 71 74 T: T; V\u{e4} T\u{f6} T\u{ef} Y\u{f6} f\u{ef}";
/// Most pairs in a list, and most of them that are measured to put them in order.
const MAX_PAIRS: usize = 200_000;
const MEASURED: usize = 5_000;
/// Most letters of a group tried to show an exception by one its value applies to.
const TRIED: usize = 64;

/// Which pairs the list has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Which {
    /// The common pairs of every script.
    #[default]
    Common,
    /// Those of one script.
    Of(Script),
    All,
    /// Those the font keeps for a letter without its group.
    Exceptions,
    /// Those of the common ones and of the font's own that touch at the held weight.
    Touching,
    /// Those of letters and groups the font does not have. They are no pairs of letters, so this list stays empty.
    Idle,
    /// Those of the pair list that was opened last.
    File,
}

/// The order they stand in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// The ones one meets most first.
    #[default]
    Frequency,
    Left,
    Right,
    /// The closest letters first.
    Distance,
}

/// What the list was made for.
#[derive(Clone, Debug, PartialEq)]
struct Made {
    which: Which,
    sort: Sort,
    find: String,
    letters: usize,
    kerning: usize,
    /// The weight, where the letters are measured.
    weight: Option<WeightKey>,
}

/// Where the rows of a pair list lie, how many there are, and the letters of the font they were read for.
type FileOf = (usize, usize, usize);

/// The list's state.
#[derive(Default)]
pub struct Pairs {
    pub which: Which,
    pub sort: Sort,
    pub find: String,
    list: Rc<Vec<Pair>>,
    made: Option<Made>,
    file: Option<(FileOf, Vec<Pair>)>,
}

impl Pairs {
    /// Has the pairs of the rows of the pair list that is open; `None` without one.
    pub fn follow_file(&mut self, rows: Option<&[PairListRow]>, doc: &Doc) {
        let of = rows.map(|rows| (rows.as_ptr() as usize, rows.len(), Rc::as_ptr(&doc.order) as usize));
        if self.file.as_ref().map(|(was, _)| *was) != of {
            self.file = of.zip(rows).map(|(of, rows)| (of, listed(rows, doc)));
            self.made = None;
        }
    }

    pub fn has_file(&self) -> bool {
        self.file.is_some()
    }

    /// The pairs shown now. While a change is open the list stays as it is.
    pub fn list(&mut self, view: &View, near: &Near, changing: bool) -> Rc<Vec<Pair>> {
        let doc = &view.doc;
        // Pairs that come and go show in the lists of what the font keeps; an order by measure is made once.
        let follows = matches!(self.which, Which::All | Which::Exceptions) && self.sort != Sort::Distance;
        let old = self.made.as_ref().map_or(0, |m| m.kerning);
        let kerning = match &doc.kerning {
            Some(_) if follows && changing => old,
            Some(index) if follows => Arc::as_ptr(index) as usize,
            _ => 0,
        };
        let measures = self.which == Which::Touching || self.sort == Sort::Distance;
        let weight = measures.then(|| view.key());
        let made = Made {
            which: self.which,
            sort: self.sort,
            find: self.find.trim().to_string(),
            letters: Rc::as_ptr(&doc.order) as usize,
            kerning,
            weight,
        };
        if self.made.as_ref() != Some(&made) {
            self.list = Rc::new(self.make(view, near, &made.find));
            self.made = Some(made);
        }
        Rc::clone(&self.list)
    }

    fn make(&self, view: &View, near: &Near, find: &str) -> Vec<Pair> {
        let doc = &view.doc;
        if !find.is_empty() {
            let letters = doc.letters(find);
            return match letters.as_slice() {
                [] => Vec::new(),
                [one] => with(doc, one, common(doc).into_iter().chain(stored(view))),
                _ => within(&Reading::of(view, find)),
            };
        }
        // Between two drawings a letter comes a pass after it was asked for: there they are measured in the first one.
        let at = if view.weight().is_some_and(|w| w.drawn.is_some()) { view.clone() } else { view.at(doc.start) };
        let gap = |p: &Pair| near.gap(&at.get(&p.0), &at.get(&p.1), at.kern(&p.0, &p.1), at.em(), to_left(view, p));
        let list = match self.which {
            Which::Common => common(doc),
            Which::Of(script) => reading::common(doc, script),
            Which::All => stored(view),
            Which::Exceptions => exceptions(view),
            Which::Touching => {
                let mut seen = HashSet::new();
                let all = common(doc).into_iter().chain(stored(view)).filter(|p| seen.insert(p.clone())).take(MEASURED);
                all.filter(|p| !joined(doc, p) && gap(p).is_some_and(|gap| gap <= 0.0)).collect()
            }
            Which::Idle => Vec::new(),
            Which::File => self.file.as_ref().map(|(_, pairs)| pairs.clone()).unwrap_or_default(),
        };
        let order = &doc.order.at;
        let place = |name: &Arc<str>| order.get(name).copied().unwrap_or(usize::MAX);
        match self.sort {
            Sort::Frequency if self.which == Which::All => {
                let often: HashMap<Pair, usize> = common(doc).into_iter().enumerate().map(|(i, p)| (p, i)).collect();
                let mut list = list;
                list.sort_by_key(|p| often.get(p).copied().unwrap_or(usize::MAX));
                list
            }
            Sort::Frequency => list,
            Sort::Left => sorted_by(list, |p| (place(&p.0), place(&p.1))),
            Sort::Right => sorted_by(list, |p| (place(&p.1), place(&p.0))),
            Sort::Distance => sorted(list, |p| gap(p).unwrap_or(f64::MAX)),
        }
    }
}

/// The pairs of the rows of a pair list whose letters the font has. A group stands there with its first letter.
fn listed(rows: &[PairListRow], doc: &Doc) -> Vec<Pair> {
    let map = char_map(&doc.font);
    let order = &doc.order;
    let letter = |word: &str, at: Side| -> Option<Arc<str>> {
        let nth = match Stored::parse(word).ok()? {
            Stored::Glyph(name) => order.at.get(name.as_str()).copied(),
            Stored::Group(group) => {
                let index = doc.kerning.as_ref()?;
                index.members(group_side(at), &group).filter_map(|n| order.at.get(n).copied()).min()
            }
        };
        order.entries.get(nth?).map(|e| Arc::clone(&e.name))
    };
    let pairs = rows.iter().filter_map(|row| row_pair(&doc.font, &map, row)?.ok());
    pairs.filter_map(|(first, second)| Some(reading::pair(doc, letter(&first, Side::Left)?, letter(&second, Side::Right)?))).take(MAX_PAIRS).collect()
}

fn sorted_by<K: Ord>(mut list: Vec<Pair>, key: impl Fn(&Pair) -> K) -> Vec<Pair> {
    list.sort_by_key(key);
    list
}

/// The place of `pair` in `list`.
pub fn place(list: &[Pair], pair: &Pair) -> Option<usize> {
    list.iter().position(|p| p == pair)
}

/// The first of `list` that has the letter `glyph`, as the one read first if there is one. A letter read from right to
/// left is there with any of its forms.
pub fn holding(doc: &Doc, list: &[Pair], glyph: &str) -> Option<Pair> {
    let has = |n: &str| n == glyph || form_of(doc, n, glyph);
    list.iter().find(|p| has(leader(doc, p))).or_else(|| list.iter().find(|p| has(&p.0) || has(&p.1))).cloned()
}

/// Whether `name` is a form of the letter `glyph`, one read from right to left.
fn form_of(doc: &Doc, name: &str, glyph: &str) -> bool {
    doc.order.to_left && plain(name) == glyph && doc.order.flow(glyph) == Flow::ToLeft
}

/// The smallest of `measure` first; what is over the limit follows as it was.
fn sorted(list: Vec<Pair>, measure: impl Fn(&Pair) -> f64) -> Vec<Pair> {
    let mut list = list.into_iter();
    let mut keyed: Vec<(f64, Pair)> = list.by_ref().take(MEASURED).map(|p| (measure(&p), p)).collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    keyed.into_iter().map(|(_, p)| p).chain(list).collect()
}

/// The common pairs of every script, those of the font's main script first.
fn common(doc: &Doc) -> Vec<Pair> {
    let mut list = Vec::new();
    let mut rest = vec![Script::Hebrew, Script::Arabic];
    let main = match main_of(&doc.font) {
        Some("Hebrew") => Some(Script::Hebrew),
        Some("Arabic") => Some(Script::Arabic),
        _ => None,
    };
    if let Some(main) = main {
        rest.retain(|script| *script != main);
        list = reading::common(doc, main);
    }
    list.extend(latin(doc));
    list.extend(rest.into_iter().flat_map(|script| reading::common(doc, script)));
    list
}

/// The scripts one can choose the common pairs of: those of a font with more than one.
pub fn scripts(doc: &Doc) -> Vec<Script> {
    let list: Vec<Script> = [Script::Hebrew, Script::Arabic].into_iter().filter(|s| doc.order.to_left && reading::has(doc, *s)).collect();
    let latin = ['A', 'V', 'a', 'v'].into_iter().any(|c| doc.letter(c).is_some());
    if list.len() + usize::from(latin) > 1 { list } else { Vec::new() }
}

fn latin(doc: &Doc) -> Vec<Pair> {
    let of = |text: &str| {
        let letters = doc.letters(text);
        match letters.as_slice() {
            [a, b] => Some((Arc::clone(a), Arc::clone(b))),
            _ => None,
        }
    };
    COMMON.split_whitespace().filter_map(of).collect()
}

/// Every two letters that follow each other, in the order one reads.
pub fn within(text: &Reading) -> Vec<Pair> {
    let mut seen = HashSet::new();
    (0..text.gaps.len()).filter_map(|at| text.pair(at)).filter(|p| seen.insert(p.clone())).collect()
}

/// The pairs that have `glyph`, or a letter it is made from, on one side.
fn with(doc: &Doc, glyph: &Arc<str>, pairs: impl Iterator<Item = Pair>) -> Vec<Pair> {
    let base = doc.order.entry(glyph).map(|e| Arc::clone(&e.base));
    let is = |n: &Arc<str>| n == glyph || Some(n) == base.as_ref() || form_of(doc, n, glyph);
    let mut seen = HashSet::new();
    let put = |n: Arc<str>| if Some(&n) == base.as_ref() { Arc::clone(glyph) } else { n };
    let found = pairs.filter(|(a, b)| is(a) || is(b)).map(|(a, b)| (put(a), put(b)));
    found.filter(|p| seen.insert(p.clone())).collect()
}

/// Every pair the drawings of the row have, in the order of the letters, first those read from left to right. A group
/// stands there with one letter.
fn stored(view: &View) -> Vec<Pair> {
    let mut list = stored_in(view, Direction::Ltr);
    if view.doc.order.to_left {
        list.extend(stored_in(view, Direction::Rtl));
    }
    list
}

/// The pairs of one direction. One that is kept there for letters read the other way applies to nothing and is left out.
fn stored_in(view: &View, direction: Direction) -> Vec<Pair> {
    let Some(index) = &view.doc.kerning else { return Vec::new() };
    let order = &view.doc.order;
    // The first letter of a pair stands at its left or at its right.
    let (first_at, second_at) = if direction == Direction::Rtl { (Side::Right, Side::Left) } else { (Side::Left, Side::Right) };
    let mut heads: HashMap<(bool, String), Option<usize>> = HashMap::new();
    let mut found: HashSet<(usize, usize)> = HashSet::new();
    for master in view.doc.weights.iter().filter_map(|w| w.drawn.as_deref()) {
        let Ok(table) = index.table(direction, master) else { continue };
        for (first, second, _) in table.pairs() {
            if found.len() >= MAX_PAIRS {
                break;
            }
            let first = head(index, order, &mut heads, first, first_at);
            let second = head(index, order, &mut heads, second, second_at);
            if let (Some(first), Some(second)) = (first, second) {
                found.insert((first, second));
            }
        }
    }
    let mut found: Vec<(usize, usize)> = found.into_iter().collect();
    found.sort_unstable();
    let name = |i: usize| order.entries.get(i).map(|e| Arc::clone(&e.name));
    let pairs = found.into_iter().filter_map(|(first, second)| Some((name(first)?, name(second)?)));
    let pairs = pairs.map(|(first, second)| if direction == Direction::Rtl { (second, first) } else { (first, second) });
    pairs.filter(|p| order.reads(&p.0, &p.1).is_some_and(|r| r.direction == direction)).collect()
}

/// The pairs of the drawings of the row in which a letter with a group stands by its own name. A group on the other side
/// stands there with a letter that this very pair applies to; a pair that applies to none is left out.
fn exceptions(view: &View) -> Vec<Pair> {
    let Some(index) = &view.doc.kerning else { return Vec::new() };
    let order = &view.doc.order;
    let directions = if order.to_left { [Some(Direction::Ltr), Some(Direction::Rtl)] } else { [Some(Direction::Ltr), None] };
    let mut out = Vec::new();
    for direction in directions.into_iter().flatten() {
        let own = |side: &Stored, at: Position| !side.is_group() && index.group(side.name(), facing(direction, at)).is_some();
        let letters = |side: &Stored, at: Position| -> Vec<(usize, usize)> {
            let of = |name: &str| order.at.get(name).copied().zip(index.glyph_id(name));
            let mut all: Vec<(usize, usize)> = match side {
                Stored::Glyph(name) => of(name).into_iter().collect(),
                Stored::Group(group) => index.members(facing(direction, at), group).filter_map(of).collect(),
            };
            all.sort_unstable();
            all.truncate(TRIED);
            all
        };
        let mut found: HashSet<(usize, usize)> = HashSet::new();
        for master in view.doc.weights.iter().filter_map(|w| w.drawn.as_deref()) {
            let Ok(table) = index.table(direction, master) else { continue };
            for (first, second, _) in table.pairs() {
                if found.len() >= MAX_PAIRS {
                    break;
                }
                let (a, b) = (Stored::from_stored(first), Stored::from_stored(second));
                if !own(&a, Position::First) && !own(&b, Position::Second) {
                    continue;
                }
                let applies = |a: usize, b: usize| table.lookup(a, b).is_some_and(|got| got.first == first && got.second == second);
                let seconds = letters(&b, Position::Second);
                let firsts = letters(&a, Position::First);
                found.extend(
                    firsts.iter().flat_map(|a| seconds.iter().map(move |b| (a, b))).find(|(a, b)| applies(a.1, b.1)).map(|(a, b)| (a.0, b.0)),
                );
            }
        }
        let mut found: Vec<(usize, usize)> = found.into_iter().collect();
        found.sort_unstable();
        let name = |i: usize| order.entries.get(i).map(|e| Arc::clone(&e.name));
        let pairs = found.into_iter().filter_map(|(first, second)| Some((name(first)?, name(second)?)));
        let pairs = pairs.map(|(first, second)| if direction == Direction::Rtl { (second, first) } else { (first, second) });
        out.extend(pairs.filter(|p| order.reads(&p.0, &p.1).is_some_and(|r| r.direction == direction)));
    }
    out
}

/// The place of the letter that stands for a stored side: the letter, or the one its group is named after, or the
/// group's first.
fn head(index: &KernIndex, order: &Order, heads: &mut HashMap<(bool, String), Option<usize>>, stored: &str, side: Side) -> Option<usize> {
    let group = match Stored::from_stored(stored) {
        Stored::Glyph(name) => return order.at.get(name.as_str()).copied(),
        Stored::Group(group) => group,
    };
    let make = || {
        let members = || index.members(group_side(side), &group);
        let named = members().find(|n| *n == group.as_str()).and_then(|n| order.at.get(n).copied());
        named.or_else(|| members().filter_map(|n| order.at.get(n).copied()).min())
    };
    *heads.entry((side == Side::Left, group.clone())).or_insert_with(make)
}
