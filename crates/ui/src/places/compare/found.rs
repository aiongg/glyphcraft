//! What differs between the font and another one, over all letters, pairs, names and rules. It runs on a thread of its
//! own and knows nothing of the window.
//!
//! Letters go by their name, and those left over by their character. Two drawings are the same when every point lies
//! at the same place; one that only stands elsewhere is moved, not drawn anew. A compiled font has other points for the
//! same shape, so there the black is compared.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, Shape as _};
use glyphcraft_engine::cmd::stroke::shown_outline;
use glyphcraft_engine::pathops;
use glyphcraft_model::{Axis, Font, Glyph, Instance, KernTable, Layer, Master, Shape, Snippet, SourceFormat, axes, glyphs_side, side_group};

/// How far two values lie apart that count as one, in units: between sources, and with a compiled font, which rounds.
const EXACT: f64 = 1e-3;
const ROUNDED: f64 = 0.75;
/// The part of the black in which the same letter may differ between a source and a compiled font.
const SHARE: f64 = 0.01;
/// How many letters of a compiled font have their black compared point by point; the rest go by size and area.
const BLACK: usize = 4_000;
/// Most pairs and other differences that are listed.
const MAX_PAIRS: usize = 100_000;
const MAX_FACTS: usize = 2_000;
/// The longest text shown of a value.
const MAX_SHOWN: usize = 160;
/// How deep parts are followed.
const DEPTH: usize = 12;

/// In what a letter differs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct What {
    /// Its own drawing has other points or parts.
    pub drawn: bool,
    /// The same drawing stands higher or lower.
    pub moved: bool,
    /// The room beside it, and with it the width.
    pub space: bool,
    pub anchors: bool,
    /// Only a letter it is made of differs.
    pub parts: bool,
    /// Its name, or the characters it stands for.
    pub codes: bool,
}

impl What {
    fn or(self, other: What) -> What {
        What {
            drawn: self.drawn || other.drawn,
            moved: self.moved || other.moved,
            space: self.space || other.space,
            anchors: self.anchors || other.anchors,
            parts: self.parts || other.parts,
            codes: self.codes || other.codes,
        }
    }

    /// The group the letter is listed in: the one that says most.
    fn kind(self) -> Option<Kind> {
        let order = [
            (self.drawn, Kind::Drawn),
            (self.moved, Kind::Moved),
            (self.space, Kind::Space),
            (self.parts, Kind::Parts),
            (self.anchors, Kind::Anchors),
            (self.codes, Kind::Codes),
        ];
        order.into_iter().find(|(on, _)| *on).map(|(_, kind)| kind)
    }
}

/// The groups of the list, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Drawn,
    Moved,
    Space,
    /// Only the font has it.
    New,
    /// Only the other one has it.
    Gone,
    Parts,
    Anchors,
    Codes,
}

/// A letter that differs.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    /// Its name in the font; for one that is gone, the name it had.
    pub name: Arc<str>,
    /// Its name in the other font, which has it.
    pub there: Option<Arc<str>>,
    /// The font has it.
    pub here: bool,
    pub kind: Kind,
    pub what: What,
    /// The drawings of the font in which it differs, by their ids.
    pub masters: Vec<String>,
}

/// Which way a pair is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dir {
    Ltr,
    Rtl,
    Vertical,
}

impl Dir {
    pub const ALL: [Dir; 3] = [Dir::Ltr, Dir::Rtl, Dir::Vertical];

    pub fn table(self, font: &Font) -> &KernTable {
        match self {
            Dir::Ltr => &font.kerning.ltr,
            Dir::Rtl => &font.kerning.rtl,
            Dir::Vertical => &font.kerning.vertical,
        }
    }
}

/// The value of a pair at one drawing of the font: there and here.
#[derive(Clone, Debug, PartialEq)]
pub struct Values {
    pub master: String,
    pub then: Option<f64>,
    pub now: Option<f64>,
}

/// A pair whose kerning differs, at the drawings where it does. A side is a letter or a group (`@MMK_L_A`).
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub dir: Dir,
    pub first: String,
    pub second: String,
    pub values: Vec<Values>,
}

impl Pair {
    /// The largest difference.
    fn off(&self) -> f64 {
        self.values.iter().map(|v| (v.then.unwrap_or(0.0) - v.now.unwrap_or(0.0)).abs()).fold(0.0, f64::max)
    }
}

/// What a difference beside the letters and pairs is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    Name,
    /// A height at a weight.
    Height,
    Weight,
    Style,
    Feature,
    Class,
    /// Code before the features.
    Code,
}

/// A name, a height, a style or a rule that differs. A side that lacks it is `None`; code shows its first line that
/// differs.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub about: About,
    pub what: String,
    pub then: Option<String>,
    pub now: Option<String>,
}

/// Everything that differs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// The drawings both fonts have: the id here, the id there.
    pub masters: Vec<(String, String)>,
    pub letters: Vec<Letter>,
    pub pairs: Vec<Pair>,
    /// How many pairs differ, also those past the list.
    pub pair_count: usize,
    pub facts: Vec<Fact>,
}

impl Found {
    pub fn is_empty(&self) -> bool {
        self.letters.is_empty() && self.pairs.is_empty() && self.facts.is_empty()
    }
}

/// The drawings both fonts have, in the order of the font: by place and name, by place, by name; a single drawing goes
/// with a single one, and with nothing in common the ones both fonts start from do.
pub fn masters(now: &Font, then: &Font) -> Vec<(String, String)> {
    let axes_alike = !now.axes.is_empty() && now.axes.len() == then.axes.len() && now.axes.iter().zip(then.axes.iter()).all(|(a, b)| a.tag == b.tag);
    let place = |a: &Master, b: &Master| {
        axes_alike && (0..now.axes.len()).all(|i| (axes::design_value(&a.location, i) - axes::design_value(&b.location, i)).abs() < EXACT)
    };
    let name = |a: &Master, b: &Master| now.master_name(a).eq_ignore_ascii_case(then.master_name(b));
    let mut used: HashSet<&str> = HashSet::new();
    let mut found: HashMap<&str, &str> = HashMap::new();
    for pass in 0..3 {
        for a in now.masters.iter() {
            if found.contains_key(a.id.as_str()) {
                continue;
            }
            let fits = |b: &Master| match pass {
                0 => place(a, b) && name(a, b),
                1 => place(a, b),
                _ => name(a, b),
            };
            let b = then.masters.iter().find(|b| !used.contains(b.id.as_str()) && fits(b));
            if let Some(b) = b {
                used.insert(b.id.as_str());
                found.insert(a.id.as_str(), b.id.as_str());
            }
        }
    }
    if found.is_empty()
        && let (Ok(a), Ok(b)) = (now.default_master(), then.default_master())
    {
        found.insert(a.id.as_str(), b.id.as_str());
    }
    now.masters.iter().filter_map(|a| found.get(a.id.as_str()).map(|b| (a.id.clone(), (*b).to_string()))).collect()
}

/// The letters of both fonts, matched.
struct Matched<'f> {
    /// Here and there.
    both: Vec<(&'f Arc<Glyph>, &'f Arc<Glyph>)>,
    new: Vec<&'f Arc<Glyph>>,
    gone: Vec<&'f Arc<Glyph>>,
    /// The name here of a letter that has another name there, by the name there.
    renamed: HashMap<&'f str, &'f str>,
}

fn matched<'f>(now: &'f Font, then: &'f Font) -> Matched<'f> {
    let mut out = Matched { both: Vec::with_capacity(now.glyphs.len()), new: Vec::new(), gone: Vec::new(), renamed: HashMap::new() };
    let mut left: HashMap<u32, &'f Arc<Glyph>> = HashMap::new();
    for glyph in then.glyphs.iter().filter(|g| now.glyph(&g.name).is_none()) {
        for code in &glyph.unicodes {
            left.entry(*code).or_insert(glyph);
        }
    }
    let mut taken: HashSet<&str> = HashSet::new();
    for glyph in now.glyphs.iter() {
        if let Some(there) = then.glyph(&glyph.name) {
            out.both.push((glyph, there));
            continue;
        }
        let by_code = glyph.unicodes.iter().find_map(|c| left.get(c).copied()).filter(|g| !taken.contains(g.name.as_str()));
        match by_code {
            Some(there) => {
                taken.insert(there.name.as_str());
                out.renamed.insert(there.name.as_str(), glyph.name.as_str());
                out.both.push((glyph, there));
            }
            None => out.new.push(glyph),
        }
    }
    out.gone = then.glyphs.iter().filter(|g| now.glyph(&g.name).is_none() && !taken.contains(g.name.as_str())).collect();
    out
}

/// How far the drawing `a` stands from the same drawing `b`; `None` when they are not the same.
fn shift(a: &[Shape], b: &[Shape], renamed: &HashMap<&str, &str>, near: f64) -> Option<(f64, f64)> {
    if a.len() != b.len() {
        return None;
    }
    let mut by: Option<(f64, f64)> = None;
    let mut fits = |x: f64, y: f64| {
        let (dx, dy) = *by.get_or_insert((x, y));
        (dx - x).abs() <= near && (dy - y).abs() <= near
    };
    for (x, y) in a.iter().zip(b) {
        let same = match (x, y) {
            (Shape::Path(x), Shape::Path(y)) => {
                x.closed == y.closed
                    && x.nodes.len() == y.nodes.len()
                    && x.nodes.iter().zip(&y.nodes).all(|(p, q)| p.kind == q.kind && fits(p.x - q.x, p.y - q.y))
            }
            (Shape::Component(x), Shape::Component(y)) => {
                let name = renamed.get(y.glyph.as_str()).copied().unwrap_or(y.glyph.as_str());
                let [a, b, c, d, e, f] = x.affine().as_coeffs();
                let [k, l, m, n, o, p] = y.affine().as_coeffs();
                let turned = [(a, k), (b, l), (c, m), (d, n)].iter().any(|(v, w)| (v - w).abs() > 1e-4);
                x.glyph == name && !turned && x.info.smart_values == y.info.smart_values && fits(e - o, f - p)
            }
            (x, y) => x == y && fits(0.0, 0.0),
        };
        if !same {
            return None;
        }
    }
    Some(by.unwrap_or_default())
}

/// Whether the anchors differ, with the drawing `dx`, `dy` away from the other one.
fn anchors_differ(a: &Layer, b: &Layer, (dx, dy): (f64, f64)) -> bool {
    a.anchors.len() != b.anchors.len()
        || a.anchors.iter().any(|x| {
            let there = b.anchors.iter().find(|y| y.name == x.name);
            there.is_none_or(|y| (x.x - y.x - dx).abs() > EXACT || (x.y - y.y - dy).abs() > EXACT)
        })
}

/// Whether two outlines make the same black, though their points differ. `closely` compares it all over.
fn same_black(a: &BezPath, b: &BezPath, closely: bool) -> bool {
    if a.elements().is_empty() || b.elements().is_empty() {
        return a.elements().is_empty() == b.elements().is_empty();
    }
    let (x, y) = (a.bounding_box(), b.bounding_box());
    if !(x.is_finite() && y.is_finite()) {
        return false;
    }
    let far = [x.x0 - y.x0, x.y0 - y.y0, x.x1 - y.x1, x.y1 - y.y1].into_iter().any(|d| d.abs() > 2.0 * ROUNDED);
    if far {
        return false;
    }
    if closely && let Ok(off) = pathops::coverage_difference(std::slice::from_ref(a), std::slice::from_ref(b)) {
        return off.within(1.0, SHARE);
    }
    let (p, q) = (a.area().abs(), b.area().abs());
    (p - q).abs() <= SHARE * p.max(q).max(1.0)
}

/// The names of the parts of `glyph`, in any drawing.
pub fn parts(glyph: &Glyph) -> impl Iterator<Item = &str> {
    glyph.layers.iter().filter(|l| l.is_master_layer()).flat_map(|l| &l.shapes).filter_map(|s| match s {
        Shape::Component(c) => Some(c.glyph.as_str()),
        _ => None,
    })
}

/// Whether `glyph` is made of a letter in `changed`, at any depth.
fn made_of<'f>(font: &'f Font, glyph: &'f Glyph, changed: &HashSet<&str>, known: &mut HashMap<&'f str, bool>, depth: usize) -> bool {
    if depth > DEPTH {
        return false;
    }
    if let Some(known) = known.get(glyph.name.as_str()) {
        return *known;
    }
    // Set first, so that letters made of each other end.
    known.insert(glyph.name.as_str(), false);
    let mut found = false;
    for part in parts(glyph) {
        found |= changed.contains(part) || font.glyph(part).is_some_and(|g| made_of(font, g, changed, known, depth + 1));
    }
    known.insert(glyph.name.as_str(), found);
    found
}

/// Everything in which `now` differs from `then`. `goes` is told how many of how many letters are done and answers
/// whether to go on; `None` when it did not.
pub fn compare(now: &Font, then: &Font, goes: &dyn Fn(usize, usize) -> bool) -> Option<Found> {
    let masters = masters(now, then);
    let matched = matched(now, then);
    // A compiled font keeps neither the points nor the names of anchors and groups.
    let compiled = |f: &Font| f.source.format == SourceFormat::Binary;
    let loose = compiled(now) != compiled(then);
    let near = if loose { ROUNDED } else { EXACT };
    let total = 2 * matched.both.len();
    let mut black = BLACK;
    let mut whats: Vec<(What, Vec<String>)> = Vec::with_capacity(matched.both.len());
    let mut changed: HashSet<&str> = HashSet::new();
    for (i, (a, b)) in matched.both.iter().enumerate() {
        if !goes(i, total) {
            return None;
        }
        let mut all = What { codes: a.name != b.name || !same_codes(&a.unicodes, &b.unicodes), ..What::default() };
        let mut at = Vec::new();
        if !Arc::ptr_eq(a, b) {
            for (here, there) in &masters {
                let what = match (a.layer(here), b.layer(there)) {
                    (Some(x), Some(y)) => {
                        let mut by = shift(&x.shapes, &y.shapes, &matched.renamed, near);
                        if by.is_none() && loose {
                            let (p, q) = (shown_outline(now, a, here).unwrap_or_default(), shown_outline(then, b, there).unwrap_or_default());
                            let closely = black > 0;
                            black = black.saturating_sub(1);
                            by = same_black(&p, &q, closely).then_some((0.0, 0.0));
                        }
                        let off = by.unwrap_or_default();
                        What {
                            drawn: by.is_none(),
                            moved: off.1.abs() > near,
                            space: off.0.abs() > near || (x.width - y.width).abs() > near,
                            anchors: !loose && anchors_differ(x, y, off),
                            ..What::default()
                        }
                    }
                    (None, None) => What::default(),
                    _ => What { drawn: true, ..What::default() },
                };
                if what != What::default() {
                    at.push(here.clone());
                    all = all.or(what);
                }
            }
        }
        if all.drawn || all.moved || all.space {
            changed.insert(a.name.as_str());
        }
        whats.push((all, at));
    }
    // Letters whose own drawing is the same, made of one that is not.
    let gone: HashSet<&str> = matched.gone.iter().map(|g| g.name.as_str()).collect();
    let new: HashSet<&str> = matched.new.iter().map(|g| g.name.as_str()).collect();
    changed.extend(gone.iter().chain(&new));
    let mut known = HashMap::new();
    for (i, ((a, b), (what, at))) in matched.both.iter().zip(&mut whats).enumerate() {
        if !goes(matched.both.len() + i, total) {
            return None;
        }
        if what.drawn || !made_of(now, a, &changed, &mut known, 0) {
            continue;
        }
        for (here, there) in &masters {
            let (p, q) = (shown_outline(now, a, here).unwrap_or_default(), shown_outline(then, b, there).unwrap_or_default());
            let same = if loose { same_black(&p, &q, false) } else { p == q };
            // One that moved as a whole differs by that alone.
            if !same && !what.moved && !what.space {
                what.parts = true;
                if !at.contains(here) {
                    at.push(here.clone());
                }
            }
        }
    }
    let mut letters: Vec<Letter> = Vec::new();
    for ((a, b), (what, masters)) in matched.both.iter().zip(whats) {
        if let Some(kind) = what.kind() {
            letters.push(Letter { name: a.name.as_str().into(), there: Some(b.name.as_str().into()), here: true, kind, what, masters });
        }
    }
    let alone = |g: &&Arc<Glyph>, here: bool| {
        let name: Arc<str> = g.name.as_str().into();
        let kind = if here { Kind::New } else { Kind::Gone };
        Letter { there: (!here).then(|| Arc::clone(&name)), name, here, kind, what: What::default(), masters: Vec::new() }
    };
    letters.extend(matched.new.iter().map(|g| alone(g, true)));
    letters.extend(matched.gone.iter().map(|g| alone(g, false)));
    let (pairs, pair_count) = kerning(now, then, &masters, &matched.renamed, near);
    if !goes(total, total) {
        return None;
    }
    let facts = facts(now, then, &masters);
    Some(Found { masters, letters, pairs, pair_count, facts })
}

fn same_codes(a: &[u32], b: &[u32]) -> bool {
    a.len() == b.len() && a.iter().all(|c| b.contains(c))
}

/// How a side is spelled for comparing: groups in one way, a letter by its name in the font.
fn side(raw: &str, renamed: &HashMap<&str, &str>) -> String {
    match side_group(raw) {
        Some(_) => glyphs_side(raw).into_owned(),
        None => renamed.get(raw).copied().unwrap_or(raw).to_string(),
    }
}

/// The pairs that differ, the largest differences first, and how many there are.
fn kerning(now: &Font, then: &Font, masters: &[(String, String)], renamed: &HashMap<&str, &str>, near: f64) -> (Vec<Pair>, usize) {
    if Arc::ptr_eq(&now.kerning, &then.kerning) && masters.iter().all(|(a, b)| a == b) {
        return (Vec::new(), 0);
    }
    let none = HashMap::new();
    let mut off: BTreeMap<(Dir, String, String), Vec<Values>> = BTreeMap::new();
    for dir in Dir::ALL {
        for (here, there) in masters {
            let of = |font: &Font, master: &str, names: &HashMap<&str, &str>| {
                let mut out: HashMap<(String, String), f64> = HashMap::new();
                for first in dir.table(font).0.iter().filter(|m| m.master == master).flat_map(|m| &m.firsts) {
                    let left = side(&first.first, names);
                    for (second, value) in &first.seconds {
                        out.entry((left.clone(), side(second, names))).or_insert(*value);
                    }
                }
                out
            };
            let mut old = of(then, there, renamed);
            let mut add = |(first, second): (String, String), then: Option<f64>, now: Option<f64>| {
                off.entry((dir, first, second)).or_default().push(Values { master: here.clone(), then, now });
            };
            for (pair, value) in of(now, here, &none) {
                match old.remove(&pair) {
                    Some(v) if (v - value).abs() <= near => {}
                    then => add(pair, then, Some(value)),
                }
            }
            for (pair, value) in old {
                add(pair, Some(value), None);
            }
        }
    }
    let mut pairs: Vec<Pair> = off.into_iter().map(|((dir, first, second), values)| Pair { dir, first, second, values }).collect();
    let count = pairs.len();
    pairs.sort_by(|a, b| b.off().total_cmp(&a.off()));
    pairs.truncate(MAX_PAIRS);
    (pairs, count)
}

fn short(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default();
    if line.chars().count() > MAX_SHOWN { line.chars().take(MAX_SHOWN).chain(['…']).collect() } else { line.to_string() }
}

/// `manufacturerURL` as `Manufacturer URL`.
fn spoken(key: &str) -> String {
    let mut out = String::new();
    let mut small = false;
    for c in key.chars().take(MAX_SHOWN) {
        if c.is_uppercase() && small {
            out.push(' ');
        }
        small = c.is_lowercase();
        if out.is_empty() { out.extend(c.to_uppercase()) } else { out.push(c) }
    }
    out
}

/// The first line of each code that the other one lacks at that place.
fn first_off(a: &str, b: &str) -> (String, String) {
    let lines = |t: &str| -> Vec<String> { t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect() };
    let (x, y) = (lines(a), lines(b));
    let at = x.iter().zip(&y).take_while(|(p, q)| p == q).count();
    let of = |list: &[String]| short(list.get(at).map_or("", String::as_str));
    (of(&x), of(&y))
}

fn facts(now: &Font, then: &Font, masters: &[(String, String)]) -> Vec<Fact> {
    let mut out: Vec<Fact> = Vec::new();
    let mut add = |about: About, what: String, then: Option<String>, now: Option<String>| {
        if then != now && out.len() < MAX_FACTS {
            out.push(Fact { about, what, then, now });
        }
    };
    add(About::Name, "Family".into(), Some(short(&then.family_name)), Some(short(&now.family_name)));
    let version = |f: &Font| Some(format!("{}.{:03}", f.version_major, f.version_minor));
    add(About::Name, "Version".into(), version(then), version(now));
    let mut keys: Vec<&str> = Vec::new();
    for property in then.info.properties.0.iter().chain(&now.info.properties.0) {
        if !keys.contains(&property.key.as_str()) && keys.len() < MAX_FACTS {
            keys.push(&property.key);
        }
    }
    for key in keys {
        let of = |f: &Font| f.info.properties.value(key).map(short);
        add(About::Name, spoken(key), of(then), of(now));
    }
    for (here, there) in masters {
        let (Ok(a), Ok(b)) = (now.master(here), then.master(there)) else { continue };
        for def in now.metrics.iter().filter(|d| d.is_plain(&d.kind)) {
            let (x, y) = (now.metric(a, &def.kind), then.metric(b, &def.kind));
            let text = |v: Option<glyphcraft_model::MetricValue>| v.map(|v| crate::places::kit::number(v.pos));
            // A compiled font states only some heights.
            if y.is_some() {
                add(About::Height, format!("{}, {}", def.kind, now.master_name(a)), text(y), text(x));
            }
        }
    }
    let lists = |f: &Font| -> [(About, Vec<String>); 2] {
        let weights = f.masters.iter().map(|m| f.master_name(m).to_string()).collect();
        [(About::Weight, weights), (About::Style, f.instances.iter().map(|i| i.name.clone()).collect())]
    };
    for ((about, old), (_, new)) in lists(then).into_iter().zip(lists(now)) {
        for name in &old {
            if !new.contains(name) {
                add(about, short(name), Some(short(name)), None);
            }
        }
        for name in &new {
            if !old.contains(name) {
                add(about, short(name), None, Some(short(name)));
            }
        }
    }
    // Of several styles with one name, the first is held against the first.
    let mut met: HashSet<(&str, Option<&str>)> = HashSet::new();
    for new in now.instances.iter() {
        let kind = new.kind.as_deref();
        let Some(old) = then.instances.iter().find(|i| i.name == new.name && i.kind.as_deref() == kind) else { continue };
        if !met.insert((new.name.as_str(), kind)) {
            continue;
        }
        let file = |i: &Instance| Some(if i.exports { "becomes a file" } else { "no file" }.to_string());
        add(About::Style, short(&new.name), file(old), file(new));
        // A compiled font can count its axes in other units.
        if now.axes == then.axes {
            let place = |i: &Instance| {
                let at = |(n, axis): (usize, &Axis)| format!("{} {}", axis.tag, crate::places::kit::number(axes::design_value(&i.location, n)));
                Some(now.axes.iter().enumerate().map(at).collect::<Vec<String>>().join(", "))
            };
            add(About::Style, short(&new.name), place(old), place(new));
        }
    }
    let (f, g) = (&then.features, &now.features);
    for (about, old, new) in
        [(About::Feature, &f.features, &g.features), (About::Class, &f.classes, &g.classes), (About::Code, &f.prefixes, &g.prefixes)]
    {
        for (name, a, b) in snippets(old, new) {
            match (a, b) {
                (Some(a), Some(b)) => {
                    let (x, y) = if a.code.trim() == b.code.trim() { (String::new(), String::new()) } else { first_off(&a.code, &b.code) };
                    let on = |s: &Snippet, line: String| Some(if s.disabled { format!("# {line}") } else { line });
                    add(about, name, on(a, x), on(b, y));
                }
                (a, b) => {
                    let line = |s: Option<&Snippet>| s.map(|s| short(&s.code));
                    add(about, name, line(a), line(b));
                }
            }
        }
    }
    out
}

/// The snippets of both lists by name; of several with one name, the first with the first.
fn snippets<'f>(old: &'f [Snippet], new: &'f [Snippet]) -> Vec<(String, Option<&'f Snippet>, Option<&'f Snippet>)> {
    let named = |list: &'f [Snippet]| {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let mut out: Vec<((&'f str, usize), &'f Snippet)> = Vec::with_capacity(list.len());
        for s in list {
            let nth = seen.entry(s.name.as_str()).or_insert(0);
            *nth += 1;
            out.push(((s.name.as_str(), *nth), s));
        }
        out
    };
    let (old, new) = (named(old), named(new));
    let there: HashMap<_, _> = old.iter().copied().collect();
    let here: HashSet<_> = new.iter().map(|(key, _)| *key).collect();
    let mut out: Vec<_> = new.iter().map(|(key, s)| (key.0.to_string(), there.get(key).copied(), Some(*s))).collect();
    out.extend(old.iter().filter(|(key, _)| !here.contains(key)).map(|(key, s)| (key.0.to_string(), Some(*s), None)));
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_model::{Component, KernGroups};

    use super::*;

    fn font() -> Font {
        let session = crate::places::testing::font();
        let mut font = Font::clone(session.font().unwrap());
        let ids: Vec<String> = font.masters.iter().map(|m| m.id.clone()).collect();
        // A letter made of n, moved to the right.
        font.add_glyph("nn", vec![], 900.0).unwrap();
        let mut glyph = font.glyph_mut("nn").unwrap();
        glyph.layers =
            ids.iter().map(|id| Layer { shapes: vec![Shape::Component(Component::new("n", 40.0, 0.0))], ..Layer::new(id.as_str(), 900.0) }).collect();
        drop(glyph);
        font
    }

    fn off(now: &Font, then: &Font) -> Vec<(String, Kind, usize)> {
        let found = compare(now, then, &|_, _| true).unwrap();
        found.letters.iter().map(|l| (l.name.to_string(), l.kind, l.masters.len())).collect()
    }

    fn nodes(font: &mut Font, name: &str, layer: usize, f: impl Fn(&mut glyphcraft_model::Node)) {
        let mut glyph = font.glyph_mut(name).unwrap();
        for shape in &mut glyph.layers[layer].shapes {
            if let Shape::Path(path) = shape {
                path.nodes.iter_mut().for_each(&f);
            }
        }
    }

    #[test]
    fn a_style_that_is_switched_off_or_moved_is_told() {
        let mut then = font();
        let location = then.masters[0].location.clone();
        Arc::make_mut(&mut then.instances).push(Instance { name: "Book".into(), exports: true, location, ..Instance::default() });
        let mut now = then.clone();
        let style = Arc::make_mut(&mut now.instances).last_mut().unwrap();
        style.exports = false;
        style.location[0] += 7.0;
        let facts = compare(&now, &then, &|_, _| true).unwrap().facts;
        assert_eq!(facts.iter().map(|f| (f.about, f.what.as_str())).collect::<Vec<_>>(), [(About::Style, "Book"); 2]);
        assert_eq!((facts[0].then.as_deref(), facts[0].now.as_deref()), (Some("becomes a file"), Some("no file")));
    }

    #[test]
    fn every_way_to_differ_is_told_from_the_others() {
        let then = font();
        assert!(compare(&then, &then.clone(), &|_, _| true).unwrap().is_empty());

        let mut now = then.clone();
        now.glyph_mut("o").unwrap().layers[1].width += 12.0;
        assert_eq!(off(&now, &then), [("o".into(), Kind::Space, 1)], "wider at one weight");

        let mut now = then.clone();
        nodes(&mut now, "o", 0, |n| n.x += 5.0);
        assert_eq!(off(&now, &then), [("o".into(), Kind::Space, 1)], "only the room beside it");
        nodes(&mut now, "o", 0, |n| n.y += 5.0);
        assert_eq!(off(&now, &then), [("o".into(), Kind::Moved, 1)]);

        let mut now = then.clone();
        nodes(&mut now, "n", 0, |n| n.x *= 1.5);
        assert_eq!(off(&now, &then), [("n".into(), Kind::Drawn, 1), ("nn".into(), Kind::Parts, 1)], "and the letter made of it");

        let mut now = then.clone();
        now.glyph_mut("o").unwrap().name = "oh".into();
        now.glyph_mut("H").unwrap().unicodes.clear();
        assert_eq!(off(&now, &then), [("H".into(), Kind::Codes, 0), ("oh".into(), Kind::Codes, 0)], "another name goes by its character");

        let mut now = then.clone();
        now.glyphs.remove("H");
        now.add_glyph("eng", vec![0x14B], 500.0).unwrap();
        assert_eq!(off(&now, &then), [("eng".into(), Kind::New, 0), ("H".into(), Kind::Gone, 0)]);
    }

    #[test]
    fn pairs_differ_by_value_and_groups_by_any_spelling_are_one() {
        let mut then = font();
        let (light, bold) = (then.masters[0].id.clone(), then.masters[1].id.clone());
        for name in ["n", "h"] {
            then.glyph_mut(name).unwrap().kern_groups = KernGroups { right: Some("n".into()), ..KernGroups::default() };
        }
        let mut now = then.clone();
        for master in [&light, &bold] {
            Arc::make_mut(&mut then.kerning).ltr.set(master, "@MMK_L_n", "o", -20.0);
            Arc::make_mut(&mut now.kerning).ltr.set(master, "public.kern1.n", "o", -20.0);
        }
        assert!(compare(&now, &then, &|_, _| true).unwrap().pairs.is_empty());
        Arc::make_mut(&mut now.kerning).ltr.set(&bold, "public.kern1.n", "o", -35.0);
        Arc::make_mut(&mut now.kerning).rtl.set(&light, "o", "o", 90.0);
        let found = compare(&now, &then, &|_, _| true).unwrap();
        let told: Vec<_> = found.pairs.iter().map(|p| (p.dir, p.first.as_str(), p.values[0].then, p.values[0].now)).collect();
        assert_eq!(told, [(Dir::Rtl, "o", None, Some(90.0)), (Dir::Ltr, "@MMK_L_n", Some(-20.0), Some(-35.0))], "the largest first");
    }

    #[test]
    fn a_comparison_can_be_stopped() {
        let font = font();
        assert_eq!(compare(&font, &font.clone(), &|done, _| done < 2), None);
    }
}
