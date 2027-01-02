//! The characters somebody typed for a line, laid over the pieces of its ink.
//!
//! They are laid in their order, so that only the places are open. What lies under a character is learned as a shape of it, and
//! the line is laid again with that. Of letters in one piece of ink, see [`Touching`].
//!
//! A cost is `1 - likeness` plus the difference of the widths; 0 is the same shape.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::Error;
use crate::letters::{Bits, Candidate, LOOK, Row, alike};

/// Cost of a width that differs by the factor e.
const WIDTH: f64 = 0.15;
/// Gaps between letters and gaps between words, in x-heights: two groups lie at least this far
/// apart. Where a page has one group only, a word is this much farther than a letter.
const GROUPS_APART: f64 = 0.3;
const WORD_FARTHER: f64 = 0.55;
/// A line decides by its own gaps if it has at least so many of each group.
const OWN_GAPS: usize = 2;
/// A gap wider than this, and than so many times the usual gap of the page, is left out: a speck
/// beside a line, or a hole in it, would be a group of its own.
const WIDEST_GAP: f64 = 1.8;
const WIDEST_USUAL: f64 = 5.0;
/// Between the usual gap of letters and that of words: larger finds fewer spaces.
const SPACE_FROM: f64 = 0.53;

/// Cost of a character of unknown shape, and of its width differing by the factor e.
const UNKNOWN: f64 = 0.42;
const UNKNOWN_WIDTH: f64 = 0.25;
/// A piece without a character, plus its width in x-heights.
const LEFT_OVER: f64 = 0.25;
/// A character without a piece, while shapes are still being learned and after.
const NOT_FOUND_EARLY: f64 = 2.0;
const NOT_FOUND: f64 = 1.2;
/// Cost of a second and third character in one piece.
const LIGATURE: f64 = 0.22;
const LIGATURE_SHARE: f64 = 0.15;
/// Letters that touch without being a ligature, added to the cost of as many unknown letters, and their width together
/// differing by the factor e.
const TOUCHING: f64 = 0.25;
const TOUCHING_WIDTH: f64 = 0.5;
/// Such letters are not cut nearer to an end than this, in x-heights.
pub(crate) const LEAST_PART: f64 = 0.12;
/// They are cut only where each part is at most this unlike the same letter elsewhere.
const ALIKE: f64 = 0.12;
/// A space where the letters are close, and a wide gap where no space was typed.
const SPACE_TIGHT: f64 = 0.35;
const SPACE_NARROW: f64 = 0.1;
const GAP_IN_WORD: f64 = 0.25;
/// Added where the person named the piece otherwise.
const NAMED_OTHERWISE: f64 = 0.3;
/// Most characters of a line.
pub(crate) const MOST_TYPED: usize = 500;
/// Most characters in one piece of ink, and in one that the person made.
const MOST_IN_ONE: usize = 3;
const MOST_IN_MADE: usize = 5;

/// Doubt of the place of a typed character: how far another learned name may be the better one,
/// in cost, for a doubt of one half; the cost from which the place is doubtful whatever the others
/// cost; and the steps in which both doubts rise.
const TYPED_BEHIND: f64 = 0.068;
const TYPED_BEHIND_STEP: f64 = 0.010;
const TYPED_COST: f64 = 0.45;
const TYPED_COST_STEP: f64 = 0.03;

/// Characters that are much narrower or wider than the rest, for text whose shapes nobody knows.
const NARROW: &str = "iljtfrI1.,:;!'’‘”“-()[]|ſιίἰἱὶ·וזיןג׳״ії";
const WIDE: &str = "mwMWωφψῶώHNGOQDCAUVXBRKΘΤ—æœÆŒшщжюыфмШЩЖЮЫФМש";

/// What type has as one letter, in the order of reading. Any other letters in one piece of ink only touch.
const LIGATURES: &str = "ff fi fl ffi ffl fj ffj ft ct st ſt ſi ſl ſſ ſſi ſſl ch ck tz";

/// Whether several characters are a ligature.
pub fn is_ligature(text: &str) -> bool {
    LIGATURES.split(' ').any(|l| l == text)
}

/// What several letters in one piece of ink are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Touching {
    /// A ligature, or else letters that are cut apart: print.
    Cut,
    /// A ligature: separate writing.
    Ligature,
    /// One letter each: in joined writing a stroke goes from every letter to the next.
    Never,
}

/// All names of a page, by number.
#[derive(Clone, Default)]
pub(crate) struct Names {
    list: Vec<String>,
    numbers: HashMap<String, u32>,
}

impl Names {
    pub fn number(&mut self, name: &str) -> u32 {
        if let Some(&n) = self.numbers.get(name) {
            return n;
        }
        let n = self.list.len() as u32;
        self.list.push(name.to_string());
        self.numbers.insert(name.to_string(), n);
        n
    }

    /// The number of a name as the person typed it; `None` without a character.
    pub fn given(&mut self, name: &str) -> Option<u32> {
        let name: String = plain(name.trim()).chars().take(16).collect();
        (!name.is_empty()).then(|| self.number(&name))
    }

    pub fn text(&self, n: u32) -> &str {
        self.list.get(n as usize).map_or("", String::as_str)
    }
}

/// Text in one form: composed characters, and the usual apostrophe.
pub(crate) fn plain(text: &str) -> String {
    text.nfc().map(|c| if c == '\'' { '’' } else { c }).collect()
}

/// A letter whose name the person gave, by typing its line.
pub(crate) struct Sample<'a> {
    pub look: &'a [f32],
    pub width: f64,
    /// Several characters in pieces that no cut parts.
    pub one_piece: bool,
}

/// What a name looks like on a page.
#[derive(Clone)]
pub(crate) struct Model {
    looks: Vec<Box<[f32]>>,
    width: f64,
}

/// Other looks kept beside the average, for letters that are not all alike.
const OTHER_LOOKS: usize = 5;
/// Added to the cost with one of them: a letter in the wrong place would be one of them too.
const OTHER_LOOK: f64 = 0.03;
/// A sample less like the average than the usual one by more than this is left out of it.
const ODD: f64 = 0.02;

fn average<'a>(looks: impl Iterator<Item = &'a [f32]>) -> Box<[f32]> {
    let mut sum = vec![0.0f32; LOOK];
    for l in looks {
        sum.iter_mut().zip(l).for_each(|(s, v)| *s += v);
    }
    let length = sum.iter().map(|v| v * v).sum::<f32>().sqrt() + 1e-9;
    sum.iter_mut().for_each(|v| *v /= length);
    sum.into_boxed_slice()
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

impl Model {
    pub fn of(samples: &[&Sample]) -> Option<Model> {
        let mut used: Vec<&Sample> = samples.to_vec();
        let mut middle = average(used.iter().map(|s| s.look));
        if used.len() >= 3 {
            let like: Vec<f64> = used.iter().map(|s| alike(s.look, &middle)).collect();
            let least = median(like.clone()) - ODD;
            used = used.into_iter().zip(like).filter(|(_, l)| *l >= least).map(|(s, _)| s).collect();
            middle = average(used.iter().map(|s| s.look));
        }
        let width = median(used.iter().map(|s| s.width).collect());
        let mut looks = vec![middle];
        for _ in 0..OTHER_LOOKS {
            let near = |s: &Sample| looks.iter().map(|l| alike(l, s.look)).fold(f64::MIN, f64::max);
            let Some(odd) = samples.iter().min_by(|a, b| near(a).total_cmp(&near(b))).filter(|s| near(s) < 0.93) else { break };
            looks.push(odd.look.into());
        }
        (!samples.is_empty()).then_some(Model { looks, width })
    }

    fn cost(&self, c: &Candidate) -> f64 {
        let like = self.looks.iter().enumerate().map(|(i, l)| alike(l, &c.look) - if i > 0 { OTHER_LOOK } else { 0.0 }).fold(f64::MIN, f64::max);
        1.0 - like + WIDTH * (c.width.max(0.02) / self.width.max(0.02)).ln().abs()
    }
}

/// The learned names of a page.
pub(crate) type Models = BTreeMap<u32, Model>;

/// The usual gap between letters and the usual gap between words; `None` if the gaps are all alike.
fn gap_groups(gaps: &[f64], widest: f64, least: usize) -> Option<(f64, f64)> {
    let level = crate::raster::two_groups(gaps.iter().map(|g| (g / widest) as f32));
    // The level is counted in steps of 1/255 and belongs to the lower group with all of its step.
    let (words, letters): (Vec<f64>, Vec<f64>) = gaps.iter().partition(|g| (*g / widest) as f32 * 255.0 >= (level * 255.0).round() as f32 + 1.0);
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let (a, b) = (mean(&letters), mean(&words));
    (letters.len() >= least && words.len() >= least && b - a >= GROUPS_APART).then_some((a, b))
}

/// For each line the gap, in x-heights, from which on it has a space: by its own two groups of
/// gaps, or by those of the page where it is too short to have them.
pub(crate) fn word_gaps(rows: &[&Row]) -> Vec<f64> {
    // The first piece of a line has no gap on its left.
    let gaps = |r: &Row| r.gaps.iter().skip(1).map(|g| g.max(0.0)).collect::<Vec<_>>();
    let usual = median(rows.iter().flat_map(|r| gaps(r)).collect());
    let widest = WIDEST_GAP.max(WIDEST_USUAL * usual);
    let own = |r: &Row| gaps(r).into_iter().filter(|g| *g < widest).collect::<Vec<_>>();
    let all: Vec<f64> = rows.iter().flat_map(|r| own(r)).collect();
    let page = gap_groups(&all, widest, 1).unwrap_or((usual, usual + WORD_FARTHER));
    rows.iter()
        .map(|r| {
            let (a, b) = gap_groups(&own(r), widest, OWN_GAPS).unwrap_or(page);
            a + SPACE_FROM * (b - a)
        })
        .collect()
}

/// One letter of a line, by its pieces.
#[derive(Clone, Debug)]
pub(crate) struct Named {
    pub candidate: usize,
    pub name: u32,
    pub doubt: f64,
    /// Letters that touch and could not be cut apart.
    pub stuck: bool,
    /// Whether a space was typed on its left; `None` where nothing is typed.
    pub space: Option<bool>,
    /// Which characters of the typed line it is, as [`typed`] gives them: the first, and how many.
    pub chars: Option<(usize, usize)>,
}

fn level(v: f64) -> f64 {
    1.0 / (1.0 + (-v).exp())
}

fn typed_doubt(own: f64, next: f64) -> f64 {
    level((own - next - TYPED_BEHIND) / TYPED_BEHIND_STEP).max(level((own - TYPED_COST) / TYPED_COST_STEP))
}

/// One typed character with its marks, in the order from left to right.
#[derive(Clone, Debug)]
pub(crate) struct Typed {
    pub text: String,
    /// Its place in the order of reading.
    place: usize,
    /// A space on its left.
    space: bool,
}

impl Typed {
    pub fn space(&self) -> bool {
        self.space
    }
}

/// Right-to-left scripts.
fn is_right_to_left(c: char) -> bool {
    matches!(u32::from(c), 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1efff)
}

pub(crate) fn reads_leftward(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(is_right_to_left)
}

/// The characters from left to right: in a right-to-left line the words of other scripts and the
/// figures keep their own order.
pub(crate) fn typed(text: &str) -> Vec<Typed> {
    let mut out: Vec<Typed> = Vec::new();
    let mut space = false;
    for c in plain(text).chars() {
        if c.is_whitespace() || c.is_control() {
            space = true;
        } else if let Some(last) = out.last_mut().filter(|_| is_combining_mark(c) && !space) {
            last.text.push(c);
        } else if out.len() < MOST_TYPED {
            out.push(Typed { text: c.to_string(), place: out.len(), space });
            space = false;
        }
    }
    let leftward = reads_leftward(text);
    let turned = |t: &Typed| t.text.chars().next().is_some_and(is_right_to_left);
    let steady = |t: &Typed| t.text.chars().next().is_some_and(char::is_alphanumeric) && !turned(t);
    if !leftward {
        // Runs of right-to-left letters inside a left-to-right line.
        return turn_runs(out, turned);
    }
    // The whole line turned, then the steady runs in it turned back.
    let line = turn(out);
    turn_runs(line, steady)
}

/// The order turned round; a space on the left of one becomes a space on its right.
fn turn(run: Vec<Typed>) -> Vec<Typed> {
    let spaces: Vec<bool> = run.iter().map(|t| t.space).collect();
    let n = run.len();
    // The gap before run[i] lies, turned, before the one that was run[i - 1].
    run.into_iter().enumerate().map(|(i, t)| Typed { space: i + 1 < n && spaces.get(i + 1).copied().unwrap_or(false), ..t }).rev().collect()
}

fn turn_runs(line: Vec<Typed>, inside: impl Fn(&Typed) -> bool) -> Vec<Typed> {
    let mut out: Vec<Typed> = Vec::with_capacity(line.len());
    let mut run: Vec<Typed> = Vec::new();
    let flush = |run: &mut Vec<Typed>, out: &mut Vec<Typed>| {
        let before = run.first().is_some_and(|t| t.space);
        let mut turned = turn(std::mem::take(run));
        if let Some(first) = turned.first_mut() {
            first.space = before;
        }
        out.extend(turned);
    };
    for t in line {
        if inside(&t) {
            run.push(t);
        } else {
            flush(&mut run, &mut out);
            out.push(t);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// A rough width in x-heights.
fn rough_width(text: &str) -> f64 {
    let one = |c: char| {
        if is_combining_mark(c) {
            0.0
        } else if NARROW.contains(c) {
            0.5
        } else if WIDE.contains(c) {
            1.5
        } else {
            0.95
        }
    };
    text.chars().map(one).sum::<f64>().max(0.3)
}

/// Which characters of a line, as [`typed`] gives them, are one letter: known from before, so that it is not judged anew.
#[derive(Clone, Debug, Default)]
pub(crate) struct Runs {
    /// The first character, and how many. They have no character in common.
    runs: BTreeMap<usize, usize>,
    /// Characters that are judged anew, since somebody changed their letters.
    open: BTreeSet<usize>,
}

impl Runs {
    pub fn new(runs: &[(usize, usize)]) -> Self {
        let mut sorted = runs.to_vec();
        sorted.sort_unstable();
        let (mut out, mut end) = (Runs::default(), 0);
        for (at, count) in sorted {
            if count > 0 && at >= end && at.saturating_add(count) <= MOST_TYPED {
                if count == 1 {
                    _ = out.open.insert(at)
                } else {
                    _ = out.runs.insert(at, count)
                }
                end = at + count;
            }
        }
        out
    }

    pub fn open(&mut self, chars: impl IntoIterator<Item = usize>) {
        for i in chars {
            if let Some((at, count)) = self.around(i) {
                self.runs.remove(&at);
                self.open.extend(at..at + count);
            }
            self.open.insert(i);
        }
    }

    /// As [`Runs::new`] takes them.
    pub fn list(&self) -> Vec<(usize, usize)> {
        let mut all: Vec<_> = self.runs.iter().map(|(at, count)| (*at, *count)).chain(self.open.iter().map(|at| (*at, 1))).collect();
        all.sort_unstable();
        all
    }

    /// The same where only ligatures are letters of more than one character: others were joined by the person.
    pub fn before_repairs(&self, text: &str) -> Runs {
        let chars = typed(text);
        let mut out = self.clone();
        for (&at, &count) in &self.runs {
            let mut run: Vec<&Typed> = chars.get(at..at + count).into_iter().flatten().collect();
            run.sort_by_key(|t| t.place);
            if !is_ligature(&run.iter().map(|t| t.text.as_str()).collect::<String>()) {
                out.open(at..at + count);
            }
        }
        out
    }

    fn around(&self, i: usize) -> Option<(usize, usize)> {
        self.runs.range(..=i).next_back().map(|(at, count)| (*at, *count)).filter(|(at, count)| i < at + count)
    }

    /// How many characters the letter has that begins at `i` in a text of `m`: 0 inside of a letter, `None` where it is judged.
    fn length(&self, i: usize, m: usize) -> Option<usize> {
        if self.open.contains(&i) {
            return None;
        }
        Some(match self.around(i) {
            Some((at, count)) if at == i && at + count <= m => count,
            Some((at, count)) if at + count <= m => 0,
            _ => 1,
        })
    }
}
/// Characters that can be one letter, from a place in the text on.
struct Run {
    count: usize,
    name: u32,
    /// How wide it roughly is, in x-heights.
    width: f64,
    /// It is a letter by itself: one character, or a ligature. Others only touch.
    one: bool,
}

/// What was typed for a line, with the letters its characters can be.
pub(crate) struct Text {
    chars: Vec<Typed>,
    /// For each character its name and how wide it roughly is.
    single: Vec<(u32, f64)>,
    /// For each character the letters that begin with it.
    runs: Vec<Vec<Run>>,
    judged: Vec<bool>,
    touching: Touching,
}

impl Text {
    /// `held`: which characters are one letter, where that is known from before.
    pub fn new(text: &str, held: Option<&Runs>, touching: Touching, names: &mut Names) -> Text {
        let chars = typed(text);
        let single: Vec<(u32, f64)> = chars.iter().map(|t| (names.number(&t.text), rough_width(&t.text))).collect();
        let m = chars.len();
        let length = |i: usize| held.and_then(|held| held.length(i, m));
        let is_letter = |t: &Typed| t.text.chars().next().is_some_and(char::is_alphabetic);
        let mut runs = Vec::with_capacity(m);
        for i in 0..m {
            let mut list = Vec::new();
            let known = length(i);
            for count in 1..=MOST_IN_MADE.max(known.unwrap_or(0)) {
                let Some(run) = chars.get(i..i + count) else { break };
                let can_join = || run.iter().all(is_letter) && run.iter().skip(1).all(|t| !t.space);
                let one = known == Some(count);
                // Characters of a letter that is known are in no other.
                if known == Some(0) || (!one && !(0..count).all(|k| matches!(length(i + k), None | Some(1)))) {
                    continue;
                }
                if count > 1 && !one && !can_join() {
                    break;
                }
                let mut order: Vec<&Typed> = run.iter().collect();
                order.sort_by_key(|t| t.place);
                let name: String = order.iter().map(|t| t.text.as_str()).collect();
                let judged = || (0..count).all(|k| length(i + k).is_none());
                let one = one || count == 1 || (touching != Touching::Never && is_ligature(&name) && judged());
                list.push(Run { count, name: names.number(&name), width: rough_width(&name), one });
            }
            runs.push(list);
        }
        let judged = (0..m).map(|i| length(i).is_none()).collect();
        Text { chars, single, runs, judged, touching }
    }

    /// Whether it is not known from before which letter begins with the character `i`.
    fn is_judged(&self, i: usize) -> bool {
        self.judged.get(i).copied().unwrap_or(true)
    }

    /// All characters, without spaces, in the order of reading.
    pub fn name(&self) -> String {
        let mut order: Vec<&Typed> = self.chars.iter().collect();
        order.sort_by_key(|t| t.place);
        order.iter().map(|t| t.text.as_str()).collect()
    }
}

fn cost(models: &Models, name: u32, width: f64, c: &Candidate) -> f64 {
    models.get(&name).map_or_else(|| UNKNOWN + UNKNOWN_WIDTH * (c.width.max(0.02) / width).ln().abs(), |model| model.cost(c))
}

/// The usual width of a letter in x-heights.
fn usual_width(models: &Models, (name, width): (u32, f64)) -> f64 {
    models.get(&name).map_or(width, |model| model.width)
}

/// The column at which a piece is cut that holds `count` letters from the character `first` on, between the first of them and the
/// others: where the ink is thin and both sides are most like their letters. `None` if one of them isn't like its letter there.
pub(crate) fn parting(row: &Row, atom: usize, text: &Text, (first, count): (usize, usize), models: &Models) -> Option<usize> {
    let bits = &row.atoms.get(atom)?.bits;
    let (one, rest) = text.single.get(first..first + count)?.split_first().filter(|(_, rest)| !rest.is_empty())?;
    // What is known of a side that holds several letters is their width.
    let sides =
        [(Some(one), usual_width(models, *one)), (rest.first().filter(|_| rest.len() == 1), rest.iter().map(|t| usual_width(models, *t)).sum())];
    let models = sides.map(|(one, _)| one.map(|(name, _)| models.get(name)));
    // Nothing is known of how one of them looks.
    if models.iter().any(|m| matches!(m, Some(None))) {
        return None;
    }
    let own = |side: usize, bits: &Bits| {
        let c = row.seen(bits);
        let wide = sides.get(side).map_or(1.0, |s| s.1);
        match models.get(side).copied().flatten().flatten() {
            Some(model) => model.cost(&c),
            None => UNKNOWN + TOUCHING_WIDTH * (c.width.max(0.02) / wide.max(0.02)).ln().abs(),
        }
    };
    let least = (LEAST_PART * row.x_height).ceil() as usize;
    let columns = bits.columns();
    let places = columns.iter().enumerate().take(bits.w.saturating_sub(least)).skip(least.max(1));
    let tried = places.filter_map(|(k, ink)| {
        let x = bits.x + k;
        let (left, right) = bits.parted(|at, _| at < x);
        let unlike = [own(0, &left?), own(1, &right?)];
        Some((ink / row.x_height + unlike.iter().sum::<f64>(), x, unlike))
    });
    let (_, x, unlike) = tried.min_by(|a, b| a.0.total_cmp(&b.0))?;
    let alike = models.iter().zip(unlike).all(|(model, unlike)| model.is_none() || unlike <= ALIKE);
    alike.then_some(x)
}

/// Pieces that hold several letters without being one: the piece, the first of the characters and how many.
pub(crate) type Stuck = (usize, usize, usize);

/// The result of laying typed text over a line.
#[derive(Clone, Debug, Default)]
pub(crate) struct Laid {
    pub letters: Vec<Named>,
    /// Typed characters without ink, in the order of reading.
    pub missing: Vec<String>,
    pub stuck: Vec<Stuck>,
}

/// Lays the typed characters over the line. `early`: shapes are still being learned.
pub(crate) fn lay(row: &Row, text: &Text, models: &Models, early: bool) -> Laid {
    let (m, n) = (text.chars.len(), row.atoms.len());
    let mut costs: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
    for run in text.runs.iter().flatten().filter(|run| run.one) {
        costs.entry(run.name).or_insert_with(|| row.candidates.iter().map(|c| cost(models, run.name, run.width, c)).collect());
    }
    let edge = |i: usize| row.atoms.get(i).map_or((0.0, 0.0), |a| (a.bits.x as f64, (a.bits.x + a.bits.w) as f64));
    let starts: Vec<usize> = (0..=n).map(|j| row.candidates.partition_point(|c| c.first < j)).collect();
    let not_found = if early { NOT_FOUND_EARLY } else { NOT_FOUND };
    #[derive(Clone, Copy)]
    enum Move {
        Start,
        Skip,
        Missing,
        Letter { count: usize, candidate: usize, name: u32, own: f64 },
        Stuck { count: usize, candidate: usize, name: u32 },
    }
    let width = n + 1;
    let mut best = vec![(f64::MAX, Move::Start); (m + 1) * width];
    if let Some(b) = best.first_mut() {
        b.0 = 0.0;
    }
    let improve = |best: &mut Vec<(f64, Move)>, i: usize, j: usize, cost: f64, by: Move| {
        if let Some(b) = best.get_mut(i * width + j).filter(|b| cost < b.0) {
            *b = (cost, by);
        }
    };
    for i in 0..=m {
        for j in 0..=n {
            let Some(&(here, _)) = best.get(i * width + j).filter(|b| b.0 < f64::MAX) else { continue };
            if j < n {
                let (l, r) = edge(j);
                let small = LEFT_OVER + LEFT_OVER * ((r - l) / row.x_height).min(1.2);
                improve(&mut best, i, j + 1, here + small, Move::Skip);
            }
            let (Some(t), Some(runs), Some(atom)) = (text.chars.get(i), text.runs.get(i), row.atoms.get(j)) else {
                if i < m {
                    improve(&mut best, i + 1, j, here + not_found, Move::Missing);
                }
                continue;
            };
            improve(&mut best, i + 1, j, here + not_found, Move::Missing);
            let gap = if i > 0 && j > 0 {
                let gap = (edge(j).0 - edge(j - 1).1) / row.x_height;
                match (t.space, gap) {
                    (true, g) if g < 0.12 => SPACE_TIGHT,
                    (true, g) if g < 0.25 => SPACE_NARROW,
                    (true, _) => 0.0,
                    (false, g) => (GAP_IN_WORD * (g - 0.45).max(0.0)).min(0.3),
                }
            } else {
                0.0
            };
            // A piece that the person made or named is one letter, whatever its characters are.
            let made = atom.whole || atom.name.is_some();
            let from = starts.get(j).copied().unwrap_or(0);
            for (k, c) in row.candidates.iter().enumerate().skip(from).take_while(|(_, c)| c.first == j) {
                for run in runs {
                    if run.one || made {
                        // Pieces that stand apart are no ligature, unless they were known to be one.
                        if run.count > 1 && !made && text.is_judged(i) && (c.first + 1..=c.last).any(|z| !row.is_cut(z)) {
                            continue;
                        }
                        let own = costs.get(&run.name).and_then(|v| v.get(k)).copied().unwrap_or_else(|| cost(models, run.name, run.width, c));
                        let own = match atom.name {
                            Some(given) if given == run.name => 0.0,
                            Some(_) => own + NAMED_OTHERWISE,
                            None => own,
                        };
                        let extra = (run.count - 1) as f64;
                        let cost = here + (own + c.cost + LIGATURE * extra) * (1.0 + LIGATURE_SHARE * extra) + gap;
                        improve(&mut best, i + run.count, c.last + 1, cost, Move::Letter { count: run.count, candidate: k, name: run.name, own });
                    } else if text.touching == Touching::Cut && run.count <= MOST_IN_ONE && c.first == c.last {
                        let wide: f64 = text.single.get(i..i + run.count).into_iter().flatten().map(|t| usual_width(models, *t)).sum();
                        let off = (c.width.max(0.02) / wide.max(0.02)).ln().abs();
                        let cost = here + c.cost + gap + UNKNOWN * run.count as f64 + TOUCHING + TOUCHING_WIDTH * off;
                        improve(&mut best, i + run.count, c.last + 1, cost, Move::Stuck { count: run.count, candidate: k, name: run.name });
                    }
                }
            }
        }
    }
    let mut out = Laid::default();
    let (mut i, mut j) = (m, n);
    let mut missing: Vec<usize> = Vec::new();
    while let Some(&(_, by)) = best.get(i * width + j) {
        let (count, letter) = match by {
            Move::Start => break,
            Move::Skip => {
                j -= 1;
                continue;
            }
            Move::Missing => {
                i -= 1;
                missing.push(i);
                continue;
            }
            Move::Letter { count, candidate, name, own } => {
                let others = models.iter().filter(|(n, _)| **n != name);
                let next = others.filter_map(|(n, model)| match costs.get(n) {
                    Some(costs) => costs.get(candidate).copied(),
                    None => Some(model.cost(row.candidates.get(candidate)?)),
                });
                (count, Named { candidate, name, doubt: typed_doubt(own, next.fold(f64::MAX, f64::min)), stuck: false, space: None, chars: None })
            }
            Move::Stuck { count, candidate, name } => (count, Named { candidate, name, doubt: 1.0, stuck: true, space: None, chars: None }),
        };
        i -= count;
        j = row.candidates.get(letter.candidate).map_or(0, |c| c.first);
        if letter.stuck {
            out.stuck.push((j, i, count));
        }
        out.letters.push(Named { chars: Some((i, count)), ..letter });
    }
    out.letters.reverse();
    // A space before a character without ink stands before the next one that has some.
    let mut from = 0;
    for letter in &mut out.letters {
        let at = letter.chars.map_or(from, |(at, _)| at);
        letter.space = Some(text.chars.get(from..=at).is_some_and(|run| run.iter().any(Typed::space)));
        from = at + 1;
        // What the person called a letter stays, whatever the text says.
        if let Some(name) = row.candidates.get(letter.candidate).and_then(|c| row.atoms.get(c.first)).and_then(|a| a.name) {
            (letter.name, letter.doubt) = (name, 0.0);
        }
    }
    // So does a letter whose place the person marked, or that has a name by hand.
    for (k, c) in row.candidates.iter().enumerate().filter(|(_, c)| c.first == c.last) {
        let Some(atom) = row.atoms.get(c.first).filter(|a| a.marked || a.name.is_some()) else { continue };
        if !out.letters.iter().any(|l| row.candidates.get(l.candidate).is_some_and(|o| (o.first..=o.last).contains(&c.first))) {
            let (name, doubt) = atom.name.map_or((u32::MAX, 1.0), |n| (n, 0.0));
            out.letters.push(Named { candidate: k, name, doubt, stuck: false, space: None, chars: None });
        }
    }
    out.letters.sort_by_key(|l| row.candidates.get(l.candidate).map(|c| c.first));
    let mut gone: Vec<&Typed> = missing.iter().filter_map(|&i| text.chars.get(i)).collect();
    gone.sort_by_key(|t| t.place);
    out.missing = gone.into_iter().map(|t| t.text.clone()).collect();
    out
}

/// Cost of a line of the page, or of the text, that has no partner.
const NO_PARTNER: f64 = 0.4;
/// The same for a word before the first or after the last one of the page: a text seldom begins and ends with its page.
const OUTSIDE: f64 = 0.25;
/// Width of a space in x-heights.
const SPACE_WIDTH: f64 = 0.6;
/// How far characters take the line on, in x-heights: medians of typefaces with open licences. Others are [`USUAL_ADVANCE`].
const ADVANCES: [(f64, &str); 8] = [
    (0.4, "’‘"),
    (0.6, "fijltſI.,;:![]ιΙіוזין"),
    (0.8, "rsJ?-()“”/ζξςτгзגנ"),
    (1.2, "hnpußABCEKPRTVXYZαβημπσΒΔΕΖΞΡΣΤΥΧдийнпрцъАБВЕКРТУХЧЬЯאהחטמסעפףק"),
    (1.4, "wDGHNOQU&φψωΑΘΚΛΝΟΩмфыДИЙЛНОПСЦЪЭםשת"),
    (1.6, "mæœΗΠΦΨжшщюФ"),
    (1.8, "MWÆŒ—ΜМЫ"),
    (2.0, "ЖШЩЮ"),
];
const USUAL_ADVANCE: f64 = 1.0;

/// How wide a word roughly is, in x-heights.
fn word_width(word: &str) -> f64 {
    let one = |c: char| match ADVANCES.iter().find(|(_, all)| all.contains(c)) {
        Some((wide, _)) => *wide,
        None if is_combining_mark(c) => 0.0,
        None => USUAL_ADVANCE,
    };
    word.chars().map(|c| one(c.nfd().next().unwrap_or(c))).sum::<f64>().max(0.3)
}

fn line_width(text: &str) -> f64 {
    text.split_whitespace().map(|w| word_width(w) + SPACE_WIDTH).sum::<f64>().max(0.3)
}

/// A line of the page for [`share_out`].
pub(crate) struct Slot {
    /// In x-heights.
    pub width: f64,
    /// The widths of its words, in the order of reading.
    pub words: Vec<f64>,
}

/// Pasted text to the lines of a page. A text with the page's line breaks keeps them, and lines
/// that only one of the two has are passed over; running text is broken where its words lie.
pub(crate) fn share_out(text: &str, slots: &[Slot], cancel: &dyn Fn() -> bool) -> Result<Vec<Option<String>>, Error> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() == slots.len() {
        return Ok(lines.into_iter().map(|l| Some(l.to_string())).collect());
    }
    let mean = |v: f64, n: usize| v / n.max(1) as f64;
    let own = mean(lines.iter().map(|l| line_width(l)).sum(), lines.len());
    let page = mean(slots.iter().map(|s| s.width).sum(), slots.len());
    if lines.len() > 1 && own < 1.6 * page { share_lines(&lines, slots, cancel) } else { share_words(text, slots, cancel) }
}

/// Lines of text to lines of the page, in their order, by the widths of their words.
fn share_lines(lines: &[&str], slots: &[Slot], cancel: &dyn Fn() -> bool) -> Result<Vec<Option<String>>, Error> {
    let found: Vec<Vec<(usize, f64)>> = slots.iter().map(|s| s.words.iter().map(|w| (0, *w)).collect()).collect();
    let mut room = MOST_COMPARED / (found.iter().map(Vec::len).sum::<usize>() + 1);
    let words = lines.iter().map(|l| l.split_whitespace().map(|w| (w, word_width(w))).collect::<Vec<_>>());
    let words: Vec<Vec<(&str, f64)>> = words.take_while(|l| room.checked_sub(l.len()).inspect(|left| room = *left).is_some()).collect();
    // How wide the page's type is beside the rough widths: at first by the usual line, then by the lines that were found.
    let sizes = lines.iter().map(|l| line_width(l)).collect();
    let mut ratio = median(slots.iter().map(|s| s.width).collect()).max(0.1) / median(sizes).max(0.1);
    let mut pairs = Vec::new();
    for _ in 0..WIDTH_ROUNDS {
        pairs = match_lines(&found, &words, ratio, cancel)?;
        let wide = |line: Option<&Vec<(usize, f64)>>| line.map(|l| l.iter().map(|w| w.1).sum::<f64>());
        let typed = |line: Option<&Vec<(&str, f64)>>| line.map(|l| l.iter().map(|w| w.1).sum::<f64>());
        let ratios: Vec<f64> = pairs.iter().filter_map(|&(r, u)| Some(wide(found.get(r))? / typed(words.get(u))?.max(0.1))).collect();
        if ratios.is_empty() {
            break;
        }
        ratio = median(ratios).max(0.01);
    }
    let mut out = vec![None; slots.len()];
    for (r, u) in pairs {
        if let Some(o) = out.get_mut(r) {
            *o = lines.get(u).map(|l| l.to_string());
        }
    }
    Ok(out)
}

/// Which lines of the page, each with the widths of its words, are which lines of the text.
fn match_lines(found: &[Vec<(usize, f64)>], words: &[Vec<(&str, f64)>], ratio: f64, cancel: &dyn Fn() -> bool) -> Result<Vec<(usize, usize)>, Error> {
    // The usual cost of a word, were the one the other.
    let fit = |r: usize, u: usize| {
        let (Some(found), Some(words)) = (found.get(r), words.get(u)) else { return Ok(None) };
        Ok(Some(match_words(found, words, (ratio, NO_PARTNER), cancel)?.0 / found.len().max(words.len()).max(1) as f64))
    };
    let (rows, n) = (found.len(), words.len());
    let wide = n + 1;
    // For each line of the page and of the text the cost up to there, and the step that led there.
    let mut best = vec![(f64::MAX, (0usize, 0usize)); (rows + 1) * wide];
    if let Some(b) = best.first_mut() {
        b.0 = 0.0;
    }
    for r in 0..=rows {
        for u in 0..=n {
            let here = best.get(r * wide + u).map_or(f64::MAX, |b| b.0);
            for (step, cost) in [((1, 1), fit(r, u)?), ((1, 0), Some(NO_PARTNER)), ((0, 1), Some(NO_PARTNER))] {
                let (to_row, to_unit) = (r + step.0, u + step.1);
                if let Some(cost) = cost
                    && to_row <= rows
                    && to_unit <= n
                    && let Some(b) = best.get_mut(to_row * wide + to_unit).filter(|b| here + cost < b.0)
                {
                    *b = (here + cost, step);
                }
            }
        }
    }
    let mut pairs = Vec::new();
    let (mut r, mut u) = (rows, n);
    while let Some(&(_, step)) = best.get(r * wide + u).filter(|b| b.1 != (0, 0)) {
        (r, u) = (r - step.0, u - step.1);
        if step == (1, 1) {
            pairs.push((r, u));
        }
    }
    Ok(pairs)
}

/// Cost of the widths of two words differing by the factor e; short words differ more, so that this is added to both widths.
const WORD_WIDTH: f64 = 1.5;
const SHORT_WORD: f64 = 0.7;
/// Cost for each further word where several of the text are one on the page, or the other way round.
const WORDS_IN_ONE: f64 = 0.25;
/// Steps of the comparison: how many words of the page go with how many of the text.
const STEPS: [(usize, usize); 9] = [(1, 1), (1, 0), (0, 1), (1, 2), (2, 1), (1, 3), (3, 1), (1, 4), (4, 1)];
const LONGEST_STEP: usize = 4;
/// The widths of the type are taken from the words that were found, so many times.
const WIDTH_ROUNDS: usize = 3;
/// Most words of the page times words of the text; what comes after them in the text is left out.
const MOST_COMPARED: usize = 40_000_000;
/// So many words without ink stay with the line beside them, where they show as missing. More are not on the page.
const KEPT_WITHOUT_INK: usize = 2;

/// Running text to the lines of a page: its words are laid over the words of the whole page, in their order, by their widths.
fn share_words(text: &str, slots: &[Slot], cancel: &dyn Fn() -> bool) -> Result<Vec<Option<String>>, Error> {
    let found: Vec<(usize, f64)> = slots.iter().enumerate().flat_map(|(r, s)| s.words.iter().map(move |w| (r, *w))).collect();
    let most = MOST_COMPARED / (found.len() + 1);
    let words: Vec<(&str, f64)> = text.split_whitespace().take(most).map(|w| (w, word_width(w))).collect();
    let mut out = vec![None; slots.len()];
    if found.is_empty() || words.is_empty() {
        return Ok(out);
    }
    let (ink, typed): (f64, f64) = (found.iter().map(|f| f.1).sum(), words.iter().map(|w| w.1).sum());
    // How wide the page's type is beside the rough widths: as if both had the same text, or else words of the same length.
    let begun = [ink / typed, ink / found.len() as f64 * words.len() as f64 / typed];
    let fit = |mut ratio: f64| -> Result<(f64, Vec<Matched>), Error> {
        let (mut cost, mut steps) = match_words(&found, &words, (ratio, OUTSIDE), cancel)?;
        for _ in 1..WIDTH_ROUNDS {
            let pairs = steps.iter().filter(|(_, _, step)| *step == (1, 1));
            let ratios: Vec<f64> = pairs.filter_map(|&(i, j, _)| Some(found.get(i)?.1 / words.get(j)?.1)).collect();
            if ratios.is_empty() {
                break;
            }
            ratio = median(ratios).max(0.01);
            (cost, steps) = match_words(&found, &words, (ratio, OUTSIDE), cancel)?;
        }
        Ok((cost, steps))
    };
    let [one, other] = begun.map(fit);
    let (one, other) = (one?, other?);
    let steps = if other.0 < one.0 { other.1 } else { one.1 };
    // The line of each word; of a word without ink `None`.
    let mut line: Vec<Option<usize>> = vec![None; words.len()];
    // Ink without a word, by the place in the text: the line.
    let mut free: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(i, j, (a, b)) in &steps {
        let Some(&(row, _)) = found.get(i) else { continue };
        if b == 0 {
            free.entry(j).or_default().push(row);
        } else if a > 0 {
            line.iter_mut().skip(j).take(b).for_each(|l| *l = Some(row));
        }
    }
    let mut j = 0;
    while j < line.len() {
        let count = line.iter().skip(j).take_while(|l| l.is_none()).count();
        if count > 0 {
            let before = j.checked_sub(1).and_then(|k| line.get(k).copied().flatten());
            let after = line.get(j + count).copied().flatten();
            let beside = free.range(j..=j + count).flat_map(|(_, rows)| rows).find(|row| Some(**row) == before || Some(**row) == after);
            let of = if before == after { before } else { beside.copied().or(before).or(after) };
            if before == after || count <= KEPT_WITHOUT_INK {
                line.iter_mut().skip(j).take(count).for_each(|l| *l = of);
            }
        }
        j += count + 1;
    }
    for (row, (word, _)) in line.iter().zip(&words) {
        if let Some(o) = row.and_then(|row| out.get_mut(row)) {
            let o: &mut String = o.get_or_insert_default();
            if !o.is_empty() {
                o.push(' ');
            }
            o.push_str(word);
        }
    }
    Ok(out)
}

/// The first word of the page and of the text, and how many of each go together, see [`STEPS`].
type Matched = (usize, usize, (usize, usize));

/// Which words of the page, each with its line, are which words of the text, and the cost of it. `outside`: the cost of a word of the
/// text before or after all of the page.
fn match_words(
    found: &[(usize, f64)],
    words: &[(&str, f64)],
    (ratio, outside): (f64, f64),
    cancel: &dyn Fn() -> bool,
) -> Result<(f64, Vec<Matched>), Error> {
    let wide = words.len() + 1;
    // Costs of the last rows only, and for every place the step that led there.
    let mut costs: Vec<Vec<f64>> = vec![vec![f64::MAX; wide]; LONGEST_STEP + 1];
    let mut by = vec![u8::MAX; (found.len() + 1) * wide];
    for i in 0..=found.len() {
        if cancel() {
            return Err(Error::Cancelled);
        }
        let mut row = costs.pop().unwrap_or_default();
        row.iter_mut().for_each(|c| *c = f64::MAX);
        if let Some(first) = row.first_mut().filter(|_| i == 0) {
            *first = 0.0;
        }
        // The widths of the last one, two … words of the page, on one line.
        let mut inks = [None; LONGEST_STEP + 1];
        let mut sum = 0.0;
        for a in 1..=LONGEST_STEP.min(i) {
            let (Some(w), Some(last)) = (found.get(i - a), found.get(i - 1)) else { break };
            if w.0 != last.0 {
                break;
            }
            sum += w.1 + if a > 1 { SPACE_WIDTH * ratio } else { 0.0 };
            if let Some(ink) = inks.get_mut(a) {
                *ink = Some(sum);
            }
        }
        for j in 0..wide {
            for (n, &(a, b)) in STEPS.iter().enumerate() {
                if a > i || b > j {
                    continue;
                }
                let before = if a == 0 { row.get(j - b) } else { costs.get(a - 1).and_then(|row| row.get(j - b)) };
                let Some(&before) = before.filter(|c| **c < f64::MAX) else { continue };
                let ink = inks.get(a).copied().flatten();
                let cost = match (a, b) {
                    (0, _) if i == 0 || i == found.len() => outside,
                    (0, _) => NO_PARTNER,
                    // A speck is no word.
                    (_, 0) => NO_PARTNER * (0.25 + 0.5 * ink.unwrap_or(0.0)).min(1.0),
                    _ => {
                        let Some(ink) = ink else { continue };
                        let typed: f64 = words.get(j - b..j).into_iter().flatten().map(|w| w.1).sum::<f64>() + SPACE_WIDTH * (b - 1) as f64;
                        let off = ((ink + SHORT_WORD) / (typed * ratio + SHORT_WORD)).ln().abs();
                        WORD_WIDTH * off + WORDS_IN_ONE * (a + b - 2) as f64
                    }
                };
                if let Some(c) = row.get_mut(j).filter(|c| before + cost < **c) {
                    *c = before + cost;
                    if let Some(s) = by.get_mut(i * wide + j) {
                        *s = n as u8;
                    }
                }
            }
        }
        costs.insert(0, row);
    }
    let cost = costs.first().and_then(|row| row.last()).copied().unwrap_or(f64::MAX);
    let mut out = Vec::new();
    let (mut i, mut j) = (found.len(), words.len());
    while let Some(&step) = by.get(i * wide + j).and_then(|s| STEPS.get(*s as usize)) {
        (i, j) = (i - step.0, j - step.1);
        out.push((i, j, step));
    }
    out.reverse();
    Ok((cost, out))
}

/// Pasted text to letters that each stand alone: a character for each of them, or a word, as many as there are.
pub(crate) fn share_out_alone(text: &str, count: usize) -> Vec<Option<String>> {
    let words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let chars = typed(text);
    let one_each = words.len() != count && chars.len() == count;
    let mut all = if one_each {
        let mut chars: Vec<&Typed> = chars.iter().collect();
        chars.sort_by_key(|t| t.place);
        chars.into_iter().map(|t| t.text.clone()).collect()
    } else {
        words
    };
    all.truncate(count);
    let mut out: Vec<Option<String>> = all.into_iter().map(Some).collect();
    out.resize(count, None);
    out
}
