//! `cargo run -p glyphcraft-han-data -- han-places <folder>`: where the components of Han characters stand, into
//! `crates/glyphdata/data/han-places.bin`. The folder holds `IDS.TXT` of babelstone.co.uk; of Taiwan's CNS11643 open
//! data `CNS_stroke.txt`, `CNS_component_ref.txt` and the folder `Unicode/`; and the woff2 files of the font Jigmo
//! (CC0) in `Jigmo/`, `Jigmo2/` and `Jigmo3/`.
//!
//! The structure of a character says how it is laid out; it is walked down until the components of Taiwan's list are
//! reached. The box of each is measured on the outlines of Jigmo, whose strokes are contours of their own. Where they
//! can't be told apart, the box is that of the same component at the same place in other characters, or follows from
//! the numbers of strokes (share = strokes^0.7).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use glyphcraft_glyphdata::han_parts::{self, Kind};
use glyphcraft_glyphdata::han_places::{self, Frame, Placed};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

const OUT: &str = "crates/glyphdata/data/han-places.bin";
/// The largest file that takes the other planes too.
const MOST_BYTES: usize = 2 << 20;
/// The layouts of IDS with two and with three parts.
const TWO: &str = "⿰⿱⿴⿵⿶⿷⿸⿹⿺⿼⿽⿻㇯";
const THREE: &str = "⿲⿳";
const ONE: &str = "⿾⿿〾";
/// The layouts whose parts are told apart on the outlines.
const MEASURED: &str = "⿰⿱⿲⿳⿴⿵⿶⿷⿸⿹⿺";
const MAX_DEPTH: usize = 8;

#[derive(Clone, Debug)]
enum Ids {
    Char(u32),
    /// A part with no code point of its own.
    Unknown,
    Layout(char, Vec<Ids>),
}

fn parse(tokens: &mut std::str::Chars<'_>, depth: usize) -> Option<Ids> {
    let c = tokens.next()?;
    if depth > MAX_DEPTH * 2 {
        return None;
    }
    let count = if TWO.contains(c) {
        2
    } else if THREE.contains(c) {
        3
    } else if ONE.contains(c) {
        1
    } else if c == '{' {
        tokens.by_ref().take_while(|c| *c != '}').for_each(drop);
        return Some(Ids::Unknown);
    } else if c == '？' || c == '?' {
        return Some(Ids::Unknown);
    } else {
        return Some(Ids::Char(u32::from(c)));
    };
    let parts = (0..count).map(|_| parse(tokens, depth + 1)).collect::<Option<Vec<_>>>()?;
    Some(Ids::Layout(c, parts))
}

/// The structure of every character of the file, the form of Taiwan where it names one.
fn structures(text: &str) -> HashMap<u32, Ids> {
    let mut out = HashMap::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let mut fields = line.split('\t');
        let (Some(code), Some(_)) = (fields.next().and_then(|c| c.strip_prefix("U+")), fields.next()) else { continue };
        let Ok(code) = u32::from_str_radix(code, 16) else { continue };
        let ways: Vec<(&str, &str)> = fields.filter_map(|f| f.strip_prefix('^')?.split_once("$(")).collect();
        let taiwan = ways.iter().find(|(_, regions)| regions.contains('T'));
        let Some((way, _)) = taiwan.or_else(|| ways.first()) else { continue };
        if let Some(ids) = parse(&mut way.chars(), 0) {
            out.insert(code, ids);
        }
    }
    out
}

/// A closed outline: its points as short lines, in thousandths of the em.
type Contour = Vec<(f32, f32)>;
/// An outline with the holes in it.
type Piece = Vec<Contour>;

fn frame<'a>(points: impl Iterator<Item = &'a (f32, f32)>) -> Frame {
    let empty = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    points.fold(empty, |b, &(x, y)| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])
}

fn around(pieces: &[Piece]) -> Frame {
    frame(pieces.iter().flatten().flatten())
}

fn area(c: &Contour) -> f32 {
    let next = c.iter().cycle().skip(1);
    c.iter().zip(next).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>() / 2.0
}

fn inside((x, y): (f32, f32), c: &Contour) -> bool {
    let next = c.iter().cycle().skip(1);
    c.iter().zip(next).filter(|(a, b)| (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0).count() % 2 == 1
}

fn pieces(contours: Vec<Contour>) -> Vec<Piece> {
    let largest = contours.iter().map(area).max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0);
    let (outer, holes): (Vec<Contour>, Vec<Contour>) = contours.into_iter().partition(|c| (area(c) > 0.0) == (largest > 0.0));
    let mut out: Vec<Piece> = outer.into_iter().map(|c| vec![c]).collect();
    for hole in holes {
        let Some(&first) = hole.first() else { continue };
        let around = out.iter_mut().filter(|p| p.first().is_some_and(|o| inside(first, o)));
        match around.min_by(|a, b| a.first().map_or(0.0, area).abs().total_cmp(&b.first().map_or(0.0, area).abs())) {
            Some(piece) => piece.push(hole),
            None => out.push(vec![hole]),
        }
    }
    out
}

struct Flat {
    unit: f32,
    contours: Vec<Contour>,
    contour: Contour,
    at: (f32, f32),
}

impl Flat {
    fn put(&mut self, x: f32, y: f32) {
        self.at = (x, y);
        self.contour.push((x * self.unit, y * self.unit));
    }
}

impl OutlinePen for Flat {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.put(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.put(x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let from = self.at;
        for i in 1..=4 {
            let t = i as f32 / 4.0;
            let u = 1.0 - t;
            let at = |a: f32, b: f32, c: f32| u * u * a + 2.0 * u * t * b + t * t * c;
            self.contour.push((at(from.0, cx, x) * self.unit, at(from.1, cy, y) * self.unit));
        }
        self.at = (x, y);
    }
    fn curve_to(&mut self, c0x: f32, c0y: f32, c1x: f32, c1y: f32, x: f32, y: f32) {
        let from = self.at;
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            let u = 1.0 - t;
            let at = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
            self.contour.push((at(from.0, c0x, c1x, x) * self.unit, at(from.1, c0y, c1y, y) * self.unit));
        }
        self.at = (x, y);
    }
    fn close(&mut self) {
        if self.contour.len() > 2 {
            self.contours.push(std::mem::take(&mut self.contour));
        }
        self.contour.clear();
    }
}

/// The outlines of every wanted character the files of Jigmo draw.
fn drawings(folder: &Path, wanted: &dyn Fn(u32) -> bool) -> Result<HashMap<u32, Vec<Piece>>, String> {
    let mut out = HashMap::new();
    for family in ["Jigmo", "Jigmo2", "Jigmo3"] {
        let dir = folder.join(family);
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|e| e == "woff2"))
            .collect();
        files.sort();
        for path in files {
            let say = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
            let packed = std::fs::read(&path).map_err(|e| say(&e))?;
            let unwrapped = glyphcraft_container::woff2::decode(&packed).map_err(|e| say(&e))?;
            let font = FontRef::new(&unwrapped.sfnt).map_err(|e| say(&e))?;
            let em = f32::from(font.metrics(Size::unscaled(), LocationRef::default()).units_per_em).max(1.0);
            let outlines = font.outline_glyphs();
            for (code, glyph) in font.charmap().mappings() {
                if !wanted(code) || out.contains_key(&code) {
                    continue;
                }
                let Some(outline) = outlines.get(glyph) else { continue };
                let mut pen = Flat { unit: 1000.0 / em, contours: Vec::new(), contour: Vec::new(), at: (0.0, 0.0) };
                let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
                outline.draw(settings, &mut pen).map_err(|e| say(&e))?;
                pen.close();
                if !pen.contours.is_empty() {
                    out.insert(code, pieces(pen.contours));
                }
            }
        }
    }
    Ok(out)
}

/// How a character is made of the components of the list.
#[derive(Clone, Debug)]
enum Tree {
    Part(u16),
    Layout(char, Vec<Tree>),
}

impl Tree {
    fn numbers(&self, out: &mut Vec<u16>) {
        match self {
            Tree::Part(n) => out.push(*n),
            Tree::Layout(_, kids) => kids.iter().for_each(|k| k.numbers(out)),
        }
    }

    fn key(&self) -> Vec<u16> {
        let mut out = Vec::new();
        self.numbers(&mut out);
        out
    }
}

struct Counts {
    structures: HashMap<u32, Ids>,
    /// Strokes of a character, and of a component of the list.
    strokes: HashMap<u32, u32>,
    part_strokes: HashMap<u16, u32>,
    /// The character a component is.
    codes: HashMap<u16, u32>,
}

impl Counts {
    fn of(&self, ids: &Ids, depth: usize) -> Option<u32> {
        match ids {
            Ids::Char(c) => self.strokes.get(c).copied().or_else(|| (0x31C0..=0x31E5).contains(c).then_some(1)),
            Ids::Unknown => None,
            Ids::Layout(_, kids) if depth < MAX_DEPTH => kids.iter().map(|k| self.of(k, depth + 1)).sum(),
            Ids::Layout(..) => None,
        }
    }

    fn part(&self, number: u16) -> u32 {
        self.part_strokes.get(&number).copied().unwrap_or(2)
    }

    /// The share of a component or a group of them on the axis.
    fn weight(&self, numbers: &[u16]) -> f32 {
        (numbers.iter().map(|&n| self.part(n)).sum::<u32>().max(1) as f32).powf(0.7)
    }

    /// The layout of a character that is not itself a component of the list.
    fn expand(&self, code: u32, depth: usize) -> Option<&Ids> {
        match self.structures.get(&code)? {
            Ids::Char(other) if *other != code && depth < MAX_DEPTH => self.expand(*other, depth + 1),
            ids @ Ids::Layout(..) => Some(ids),
            _ => None,
        }
    }

    /// Shares the components of a list out over a structure, and what that costs.
    fn fit(&self, ids: &Ids, list: &[u16], depth: usize) -> (f32, Tree) {
        if let [one] = list {
            let same = matches!(ids, Ids::Char(c) if self.codes.get(one) == Some(c));
            let off = || self.of(ids, 0).map_or(2.0, |want| want.abs_diff(self.part(*one)) as f32) + 0.5;
            return (if same { 0.0 } else { off() }, Tree::Part(*one));
        }
        // Components the structure says nothing about are taken to stand one above the other.
        let stack = (10.0 * list.len() as f32, Tree::Layout('⿱', list.iter().map(|&n| Tree::Part(n)).collect()));
        let layout = match ids {
            Ids::Char(c) if depth < MAX_DEPTH => self.expand(*c, 0),
            Ids::Layout(..) if depth < MAX_DEPTH => Some(ids),
            _ => None,
        };
        let Some(Ids::Layout(op, kids)) = layout else { return stack };
        if let [only] = kids.as_slice() {
            return self.fit(only, list, depth + 1);
        }
        if list.len() < kids.len() {
            return stack;
        }
        // Where the list is cut, and for two parts in which order they are written.
        let mut ways: Vec<(f32, Vec<(usize, &[u16])>)> = Vec::new();
        let orders: &[&[usize]] = if kids.len() == 2 { &[&[0, 1], &[1, 0]] } else { &[&[0, 1, 2], &[1, 0, 2], &[0, 2, 1], &[2, 0, 1], &[1, 2, 0]] };
        let ends: Vec<Vec<usize>> = if kids.len() == 2 {
            (1..list.len()).map(|a| vec![a, list.len()]).collect()
        } else {
            (1..list.len()).flat_map(|a| (a + 1..list.len()).map(move |b| vec![a, b, list.len()])).collect()
        };
        for (turned, order) in orders.iter().enumerate() {
            for end in &ends {
                let mut cost = if turned > 0 { 0.5 } else { 0.0 };
                let (mut from, mut shares) = (0, Vec::new());
                for (&kid, &to) in order.iter().zip(end) {
                    let share = list.get(from..to).unwrap_or_default();
                    let have: u32 = share.iter().map(|&n| self.part(n)).sum();
                    let ids = kids.get(kid);
                    cost += ids.and_then(|k| self.of(k, 0)).map_or(1.0, |want| want.abs_diff(have) as f32);
                    if let (Some(Ids::Char(c)), [one]) = (ids, share)
                        && self.codes.get(one) == Some(c)
                    {
                        cost -= 2.0;
                    }
                    shares.push((kid, share));
                    from = to;
                }
                ways.push((cost, shares));
            }
        }
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best: Option<(f32, Tree)> = None;
        for (mut cost, mut shares) in ways.into_iter().take(4) {
            shares.sort_by_key(|s| s.0);
            let mut trees = Vec::with_capacity(shares.len());
            for (kid, share) in shares {
                let Some(ids) = kids.get(kid) else { continue };
                let (more, tree) = self.fit(ids, share, depth + 1);
                cost += more;
                trees.push(tree);
            }
            if best.as_ref().is_none_or(|b| cost < b.0) {
                best = Some((cost, Tree::Layout(*op, trees)));
            }
        }
        best.unwrap_or(stack)
    }
}

/// Where a piece comes in the order of the parts of a layout; `whole` is the box of all.
fn place_of(op: char, b: Frame, whole: Frame) -> f32 {
    let [l, btm, r, t] = whole;
    let (left, right, below, above) = (b[0] - l, r - b[2], b[1] - btm, t - b[3]);
    match op {
        '⿰' | '⿲' => (b[0] + b[2]) / 2.0,
        '⿱' | '⿳' => -(b[1] + b[3]) / 2.0,
        '⿴' => left.min(right).min(below).min(above),
        '⿵' => left.min(right).min(above),
        '⿶' => left.min(right).min(below),
        '⿷' => left.min(above).min(below),
        '⿸' => left.min(above),
        '⿹' => right.min(above),
        _ => left.min(below),
    }
}

/// What the other characters say about how many outlines a part has: by the part, the layout and its place in it,
/// and by the part alone.
#[derive(Default)]
struct Votes {
    at: HashMap<(Vec<u16>, char, usize), BTreeMap<usize, u32>>,
    any: HashMap<Vec<u16>, BTreeMap<usize, u32>>,
}

/// One layout to be told apart on its outlines.
struct Split {
    character: u32,
    /// The way down from the whole character.
    path: Vec<usize>,
    op: char,
    keys: Vec<Vec<u16>>,
    /// The outlines, in the order of the parts.
    pieces: Vec<Piece>,
    /// Ways to cut them, each with what the geometry says of it.
    cuts: Vec<(f32, Vec<usize>)>,
    chosen: usize,
}

impl Split {
    fn new(character: u32, path: Vec<usize>, op: char, keys: Vec<Vec<u16>>, mut pieces: Vec<Piece>) -> Option<Split> {
        let (n, k) = (pieces.len(), keys.len());
        if n < k || !MEASURED.contains(op) || !(2..=3).contains(&k) || n > 96 {
            return None;
        }
        let whole = around(&pieces);
        pieces.sort_by(|a, b| place_of(op, around(std::slice::from_ref(a)), whole).total_cmp(&place_of(op, around(std::slice::from_ref(b)), whole)));
        let boxes: Vec<Frame> = pieces.iter().map(|p| around(std::slice::from_ref(p))).collect();
        let counts: Vec<Vec<usize>> = if k == 2 {
            (1..n).map(|a| vec![a, n - a]).collect()
        } else {
            (1..n - 1).flat_map(|a| (a + 1..n).map(move |b| vec![a, b - a, n - b])).collect()
        };
        let cuts = counts
            .into_iter()
            .map(|counts| {
                let mut score = 0.0;
                let mut from = 0;
                for pair in counts.windows(2) {
                    let &[one, two] = pair else { continue };
                    let (first, second) =
                        (boxes.get(from..from + one).unwrap_or_default(), boxes.get(from + one..from + one + two).unwrap_or_default());
                    let corners = |all: &[Frame]| {
                        all.iter()
                            .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
                    };
                    if let (Some(&last), Some(&next)) = (first.last(), second.first()) {
                        score += 0.6 * (place_of(op, next, whole) - place_of(op, last, whole)).min(150.0);
                    }
                    let (a, b) = (corners(first), corners(second));
                    if "⿰⿲".contains(op) {
                        score += (b[0] - a[2]).clamp(-250.0, 80.0);
                    } else if "⿱⿳".contains(op) {
                        score += (a[1] - b[3]).clamp(-250.0, 80.0);
                    }
                    from += one;
                }
                (score, counts)
            })
            .collect();
        Some(Split { character, path, op, keys, pieces, cuts, chosen: 0 })
    }

    fn count(&self, part: usize) -> usize {
        self.cuts.get(self.chosen).and_then(|c| c.1.get(part)).copied().unwrap_or(0)
    }

    fn vote(&self, votes: &mut Votes) {
        for (i, key) in self.keys.iter().enumerate() {
            *votes.at.entry((key.clone(), self.op, i)).or_default().entry(self.count(i)).or_default() += 1;
            *votes.any.entry(key.clone()).or_default().entry(self.count(i)).or_default() += 1;
        }
    }

    /// Takes the cut on which geometry and the other characters agree most; `own` when this one has voted.
    fn choose(&mut self, votes: &Votes, own: bool) {
        let share = |all: Option<&BTreeMap<usize, u32>>, n: usize, mine: bool, weight: f32| {
            let Some(all) = all else { return 0.0 };
            let total: u32 = all.values().sum();
            let others = total.saturating_sub(u32::from(own));
            if others == 0 {
                return 0.0;
            }
            let same = all.get(&n).copied().unwrap_or(0).saturating_sub(u32::from(mine));
            weight * same as f32 / others as f32 * (others as f32 / 3.0).min(1.0)
        };
        let scores: Vec<f32> = self
            .cuts
            .iter()
            .map(|(geometry, counts)| {
                let votes: f32 = self
                    .keys
                    .iter()
                    .zip(counts)
                    .enumerate()
                    .map(|(i, (key, &n))| {
                        let mine = own && self.count(i) == n;
                        share(votes.at.get(&(key.clone(), self.op, i)), n, mine, 260.0) + share(votes.any.get(key), n, mine, 160.0)
                    })
                    .sum();
                geometry + votes
            })
            .collect();
        self.chosen = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
    }

    fn groups(&self) -> Vec<Vec<Piece>> {
        let mut from = 0;
        (0..self.keys.len())
            .map(|i| {
                let group = self.pieces.get(from..from + self.count(i)).unwrap_or_default().to_vec();
                from += self.count(i);
                group
            })
            .collect()
    }

    /// Whether most characters with these parts cut them the same way.
    fn agreed(&self, votes: &Votes) -> bool {
        self.keys.iter().enumerate().all(|(i, key)| {
            let part = |all: Option<&BTreeMap<usize, u32>>| {
                all.map_or(0.0, |all| all.get(&self.count(i)).copied().unwrap_or(0) as f32 / all.values().sum::<u32>().max(1) as f32)
            };
            part(votes.at.get(&(key.clone(), self.op, i))).max(part(votes.any.get(key))) >= 0.6
        })
    }
}

/// The box `inner` as parts of `outer`.
fn within(outer: Frame, inner: Frame) -> Frame {
    let (w, h) = ((outer[2] - outer[0]).max(1.0), (outer[3] - outer[1]).max(1.0));
    [(inner[0] - outer[0]) / w, (inner[1] - outer[1]) / h, (inner[2] - outer[0]) / w, (inner[3] - outer[1]) / h]
}

fn into(outer: Frame, part: Frame) -> Frame {
    let (w, h) = (outer[2] - outer[0], outer[3] - outer[1]);
    [outer[0] + part[0] * w, outer[1] + part[1] * h, outer[0] + part[2] * w, outer[1] + part[3] * h]
}

fn median(all: &[Frame]) -> Frame {
    std::array::from_fn(|i| {
        let mut v: Vec<f32> = all.iter().filter_map(|f| f.get(i).copied()).collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(if i < 2 { 0.0 } else { 1.0 })
    })
}

/// The two edges of a box along the axis of a layout, the first part first; `None` where its parts may reach into
/// each other.
fn along(op: char, b: Frame) -> Option<(f32, f32)> {
    match op {
        '⿰' | '⿲' => Some((b[0], b[2])),
        '⿱' | '⿳' => Some((-b[3], -b[1])),
        _ => None,
    }
}

/// Whether two parts that follow each other lie mostly over each other: their outlines were then taken for the wrong
/// parts.
fn mixed_up(op: char, frames: &[Frame]) -> bool {
    frames.windows(2).any(|pair| {
        let &[a, b] = pair else { return false };
        let (Some(a), Some(b)) = (along(op, a), along(op, b)) else { return false };
        a.1.min(b.1) - a.0.max(b.0) > 0.5 * (a.1 - a.0).min(b.1 - b.0)
    })
}

/// Cuts back parts that follow each other and reach into each other, to the middle of what they share.
fn separate(op: char, frames: &mut [Frame]) {
    let (from, to) = match op {
        '⿰' | '⿲' => (2, 0),
        '⿱' | '⿳' => (1, 3),
        _ => return,
    };
    for i in 1..frames.len() {
        let Some((before, after)) = frames.split_at_mut_checked(i) else { continue };
        let (Some(a), Some(b)) = (before.last_mut(), after.first_mut()) else { continue };
        let (Some(first), Some(second)) = (along(op, *a), along(op, *b)) else { continue };
        if first.1 > second.0 {
            let middle = (a.get(from).copied().unwrap_or(0.0) + b.get(to).copied().unwrap_or(0.0)) / 2.0;
            if let (Some(a), Some(b)) = (a.get_mut(from), b.get_mut(to)) {
                (*a, *b) = (middle, middle);
            }
        }
    }
}

/// What was measured: the boxes of the parts of each layout, by character and way down, and the usual ones.
#[derive(Default)]
struct Measured {
    boxes: HashMap<(u32, Vec<usize>), Vec<Frame>>,
    /// Parts of the box around them, by the part, the layout and its place in it.
    same: HashMap<(Vec<u16>, char, usize), Vec<Frame>>,
    at: HashMap<(char, usize), Vec<Frame>>,
}

impl Measured {
    /// The boxes of the parts of a layout that wasn't measured.
    fn usual(&self, counts: &Counts, op: char, kids: &[Tree], outer: Frame) -> Vec<Frame> {
        let keys: Vec<Vec<u16>> = kids.iter().map(Tree::key).collect();
        let weights: Vec<f32> = keys.iter().map(|k| counts.weight(k)).collect();
        let total: f32 = weights.iter().sum::<f32>().max(1.0);
        // 十 or 土 written over 戈, as in 栽 and 載, stands at its upper left.
        if let [one, two] = kids
            && let (Tree::Part(one), Tree::Part(two)) = (one, two)
        {
            let is = |n: &u16, all: &[u32]| counts.codes.get(n).is_some_and(|c| all.contains(c));
            let upper_left = into(outer, [0.02, 0.5, 0.6, 0.95]);
            if is(one, &[0x5341, 0x571F]) && is(two, &[0x6208]) {
                return vec![upper_left, outer];
            }
            if is(one, &[0x6208]) && is(two, &[0x5341, 0x571F]) {
                return vec![outer, upper_left];
            }
        }
        // A frame at the lower left that few characters have, as in 剋, stands beside what it holds.
        let op = if op == '⿺' && keys.first().is_none_or(|k| self.same.get(&(k.clone(), op, 0)).is_none_or(|s| s.len() < 3)) { '⿰' } else { op };
        let mut before = 0.0;
        let mut frames = keys
            .into_iter()
            .zip(weights)
            .enumerate()
            .map(|(i, (key, weight))| {
                let (from, to) = (before / total, (before + weight) / total);
                before += weight;
                if let Some(same) = self.same.get(&(key, op, i)).filter(|s| s.len() >= 3) {
                    return into(outer, median(same));
                }
                let mut usual = self.at.get(&(op, i)).map_or([0.0, 0.0, 1.0, 1.0], |all| median(all));
                if "⿰⿲".contains(op) {
                    (usual[0], usual[2]) = (from, to);
                } else if "⿱⿳".contains(op) {
                    (usual[1], usual[3]) = (1.0 - to, 1.0 - from);
                }
                into(outer, usual)
            })
            .collect::<Vec<_>>();
        separate(op, &mut frames);
        frames
    }

    fn place(&self, counts: &Counts, tree: &Tree, character: u32, path: &mut Vec<usize>, outer: Frame, side: Option<u8>, out: &mut Vec<Placed>) {
        match tree {
            Tree::Part(number) => out.push(Placed { number: *number, side, frame: outer }),
            Tree::Layout(op, kids) => {
                let frames = self.boxes.get(&(character, path.clone())).cloned().unwrap_or_else(|| self.usual(counts, *op, kids, outer));
                for (i, (kid, frame)) in kids.iter().zip(frames).enumerate() {
                    // left, right, top, bottom, as `han_parts::PLACES` names them.
                    let side = match (*op, i, kids.len()) {
                        ('⿰' | '⿲', 0, _) => Some(0),
                        ('⿰', 1, _) | ('⿲', 2, _) => Some(1),
                        ('⿱' | '⿳', 0, _) => Some(2),
                        ('⿱', 1, _) | ('⿳', 2, _) => Some(3),
                        _ => None,
                    };
                    path.push(i);
                    self.place(counts, kid, character, path, frame, side, out);
                    path.pop();
                }
            }
        }
    }
}

/// Tells the parts of every layout apart, from the whole characters down.
fn measure(trees: &BTreeMap<u32, Tree>, drawn: &HashMap<u32, Vec<Piece>>) -> Measured {
    let mut measured = Measured::default();
    let mut votes = Votes::default();
    let mut work: Vec<(u32, Vec<usize>, &Tree, Vec<Piece>)> =
        trees.iter().filter_map(|(&code, tree)| Some((code, Vec::new(), tree, drawn.get(&code)?.clone()))).collect();
    for _ in 0..MAX_DEPTH {
        let mut splits: Vec<(Split, &Tree)> = work
            .drain(..)
            .filter_map(|(code, path, tree, pieces)| {
                let Tree::Layout(op, kids) = tree else { return None };
                Some((Split::new(code, path, *op, kids.iter().map(Tree::key).collect(), pieces)?, tree))
            })
            .collect();
        if splits.is_empty() {
            break;
        }
        // First by geometry alone, then each by what the others chose, a few times over.
        for (split, _) in &mut splits {
            split.choose(&votes, false);
        }
        let mut all = Votes::default();
        for round in 0..5 {
            all = Votes { at: votes.at.clone(), any: votes.any.clone() };
            splits.iter().for_each(|(split, _)| split.vote(&mut all));
            if round < 4 {
                splits.iter_mut().for_each(|(split, _)| split.choose(&all, true));
            }
        }
        for (split, tree) in splits {
            if !split.agreed(&all) {
                continue;
            }
            let Tree::Layout(_, kids) = tree else { continue };
            let whole = around(&split.pieces);
            let groups = split.groups();
            let mut frames: Vec<Frame> = groups.iter().map(|g| around(g)).collect();
            if mixed_up(split.op, &frames) {
                continue;
            }
            for (i, (frame, key)) in frames.iter().zip(&split.keys).enumerate() {
                let part = within(whole, *frame);
                measured.same.entry((key.clone(), split.op, i)).or_default().push(part);
                measured.at.entry((split.op, i)).or_default().push(part);
            }
            for (i, (kid, group)) in kids.iter().zip(groups).enumerate() {
                let mut path = split.path.clone();
                path.push(i);
                work.push((split.character, path, kid, group));
            }
            separate(split.op, &mut frames);
            measured.boxes.insert((split.character, split.path), frames);
        }
        votes = all;
    }
    measured
}

/// The number in `text` at a tab-separated field.
fn fields(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.trim_start_matches('\u{feff}').lines().map(|line| line.split('\t').map(str::trim).collect())
}

fn read(folder: &Path, name: &str) -> Result<String, String> {
    let path = folder.join(name);
    std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The percentile of one edge over the boxes of all characters.
fn percentile(all: &[Frame], edge: usize, at: f32) -> f32 {
    let mut v: Vec<f32> = all.iter().filter_map(|f| f.get(edge).copied()).collect();
    v.sort_by(f32::total_cmp);
    v.get((v.len().saturating_sub(1) as f32 * at) as usize).copied().unwrap_or(0.0)
}

pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let folder = Path::new(args.first().ok_or("cargo run -p glyphcraft-han-data -- han-places <folder>")?);
    let mut unicode: HashMap<String, u32> = HashMap::new();
    for name in ["CNS2UNICODE_Unicode BMP.txt", "CNS2UNICODE_Unicode 2.txt", "CNS2UNICODE_Unicode 3.txt", "CNS2UNICODE_Unicode 15.txt"] {
        for line in fields(&read(&folder.join("Unicode"), name)?) {
            if let [cns, code, ..] = line.as_slice()
                && let Ok(code) = u32::from_str_radix(code, 16)
            {
                unicode.entry((*cns).to_string()).or_insert(code);
            }
        }
    }
    let mut cns_strokes: HashMap<String, u32> = HashMap::new();
    for line in fields(&read(folder, "CNS_stroke.txt")?) {
        if let [cns, n, ..] = line.as_slice()
            && let Ok(n) = n.parse()
        {
            cns_strokes.insert((*cns).to_string(), n);
        }
    }
    let strokes: HashMap<u32, u32> = cns_strokes.iter().filter_map(|(cns, &n)| Some((*unicode.get(cns)?, n))).collect();
    let list = han_parts::parts();
    let mut codes = HashMap::new();
    let mut part_strokes = HashMap::new();
    for part in &list.components {
        if let Kind::Character(code) = part.kind {
            codes.insert(part.number, code);
            if let Some(&n) = strokes.get(&code) {
                part_strokes.insert(part.number, n);
            }
        } else if let Kind::Form(code, _) = part.kind {
            codes.insert(part.number, code);
        }
    }
    for line in fields(&read(folder, "CNS_component_ref.txt")?) {
        if let [number, cns, ..] = line.as_slice()
            && let (Ok(number), Some(&n)) = (number.parse(), cns_strokes.get(*cns))
        {
            part_strokes.insert(number, n);
        }
    }
    let counts = Counts { structures: structures(&read(folder, "IDS.TXT")?), strokes, part_strokes, codes };

    let han = |code: u32| matches!(code, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF);
    let mut trees: BTreeMap<u32, Tree> = BTreeMap::new();
    for character in &list.characters {
        let code = character.code;
        let numbers: Vec<u16> = character.parts.iter().filter_map(|&at| list.components.get(usize::from(at)).map(|c| c.number)).collect();
        if !han(code) || numbers.len() < 2 || numbers.len() > han_places::MAX_COMPONENTS {
            continue;
        }
        // Without a layout nothing says where the components stand.
        let Some(ids) = counts.expand(code, 0) else { continue };
        trees.insert(code, counts.fit(ids, &numbers, 0).1);
    }
    println!("{} characters have a layout; reading the outlines", trees.len());
    let drawn = drawings(folder, &|code| trees.contains_key(&code))?;
    let measured = measure(&trees, &drawn);

    let whole: Vec<Frame> = drawn.values().map(|p| around(p)).collect();
    let face = [percentile(&whole, 0, 0.1), percentile(&whole, 1, 0.1), percentile(&whole, 2, 0.9), percentile(&whole, 3, 0.9)];
    let characters: Vec<(u32, Vec<Placed>)> = trees
        .iter()
        .map(|(&code, tree)| {
            let root = measured.boxes.get(&(code, Vec::new())).and(drawn.get(&code)).map_or(face, |p| around(p));
            let mut out = Vec::new();
            measured.place(&counts, tree, code, &mut Vec::new(), root, None, &mut out);
            // Cutting back parts that reach far into each other can turn a box over.
            for Placed { frame: [l, b, r, t], .. } in &mut out {
                (*l, *r) = (l.min(*r), l.max(*r));
                (*b, *t) = (b.min(*t), b.max(*t));
            }
            (code, out)
        })
        .collect();

    let mut data = han_places::write(face, &characters);
    let basic: Vec<(u32, Vec<Placed>)> = characters.iter().filter(|c| c.0 < 0x10000).cloned().collect();
    let small = han_places::write(face, &basic);
    println!("plane 0: {} characters, {} KB; all planes: {} characters, {} KB", basic.len(), small.len() / 1024, characters.len(), data.len() / 1024);
    if data.len() > MOST_BYTES {
        data = small;
    }
    let whole_measured = trees.keys().filter(|&&code| measured.boxes.contains_key(&(code, Vec::new()))).count();
    println!("{whole_measured} measured at the first level; face {face:?}");
    han_places::read(&data).ok_or("what was written doesn't read back")?;
    std::fs::write(root.join(OUT), data).map_err(|e| format!("{OUT}: {e}"))
}
