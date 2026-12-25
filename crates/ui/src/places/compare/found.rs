//! What differs between the font and another one, over all letters, pairs, names and rules. It runs on a thread of its
//! own and knows nothing of the window. Which letters go together, and what counts as the same, the engine says
//! ([`glyphcraft_engine::other_font`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_engine::cmd::stroke::shown_outline;
use glyphcraft_engine::other_font::{BLACK, Matched, What, lacking, parts, same_black};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Axis, Font, Glyph, Instance, KernTable, Snippet, axes};
use glyphcraft_spacing::kerning::{Direction, Position, Side};

/// Most pairs and other differences that are listed.
const MAX_PAIRS: usize = 100_000;
const MAX_FACTS: usize = 2_000;
/// The longest text shown of a value.
const MAX_SHOWN: usize = 160;

/// The group a letter is listed in: the one that says most.
fn kind(what: What) -> Option<Kind> {
    let order = [
        (what.drawn, Kind::Drawn),
        (what.moved, Kind::Moved),
        (what.space, Kind::Space),
        (what.parts, Kind::Parts),
        (what.anchors, Kind::Anchors),
        (what.codes, Kind::Codes),
    ];
    order.into_iter().find(|(on, _)| *on).map(|(_, kind)| kind)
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
        self.direction().table(&font.kerning)
    }

    pub fn direction(self) -> Direction {
        match self {
            Dir::Ltr => Direction::Ltr,
            Dir::Rtl => Direction::Rtl,
            Dir::Vertical => Direction::Vertical,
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
    /// It has a value there, and the font lacks one of its letters: it cannot be taken without that letter.
    pub lacks: bool,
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
    /// In English where it is a word of ours: the names of properties and of heights.
    pub what: String,
    /// The name of the master a height belongs to.
    pub at: Option<String>,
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

/// The letters of `font` made of one in `changed`, at any depth. Told from the parts up, so that no depth has to stop it
/// and the order of the letters does not count.
fn made_of<'f>(font: &'f Font, changed: &HashSet<&str>) -> HashSet<&'f str> {
    let mut users: HashMap<&str, Vec<&'f str>> = HashMap::new();
    for glyph in font.glyphs.iter() {
        for part in parts(glyph) {
            users.entry(part).or_default().push(glyph.name.as_str());
        }
    }
    let mut made = HashSet::new();
    let mut open: Vec<&str> = changed.iter().copied().collect();
    while let Some(part) = open.pop() {
        for &user in users.get(part).into_iter().flatten() {
            // Once each, so that letters made of each other end.
            if made.insert(user) {
                open.push(user);
            }
        }
    }
    made
}

/// Everything in which `now` differs from `then`. `goes` is told how many of how many letters are done and answers
/// whether to go on; `None` when it did not.
pub fn compare(now: &Font, then: &Font, data: &GlyphData, goes: &dyn Fn(usize, usize) -> bool) -> Option<Found> {
    let matched = Matched::of(now, then);
    let masters = matched.masters.clone();
    let total = 2 * matched.both.len();
    let mut black = BLACK;
    let mut whats: Vec<(What, Vec<String>)> = Vec::with_capacity(matched.both.len());
    let mut changed: HashSet<&str> = HashSet::new();
    for (i, (a, b)) in matched.both.iter().enumerate() {
        if !goes(i, total) {
            return None;
        }
        let (all, at) = matched.what(data, a, b, &mut black);
        if all.drawn || all.moved || all.space {
            changed.insert(a.name.as_str());
        }
        whats.push((all, at));
    }
    // Letters whose own drawing is the same, made of one that is not.
    let gone: HashSet<&str> = matched.gone.iter().map(|g| g.name.as_str()).collect();
    let new: HashSet<&str> = matched.new.iter().map(|g| g.name.as_str()).collect();
    changed.extend(gone.iter().chain(&new));
    let made = made_of(now, &changed);
    for (i, ((a, b), (what, at))) in matched.both.iter().zip(&mut whats).enumerate() {
        if !goes(matched.both.len() + i, total) {
            return None;
        }
        if what.drawn || !made.contains(a.name.as_str()) {
            continue;
        }
        for (here, there) in &masters {
            let (p, q) = (shown_outline(now, a, here).unwrap_or_default(), shown_outline(then, b, there).unwrap_or_default());
            let same = if matched.loose { same_black(&p, &q, false) } else { p == q };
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
        if let Some(kind) = kind(what) {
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
    let (pairs, pair_count) = kerning(now, then, &masters, &matched.renamed, matched.near);
    if !goes(total, total) {
        return None;
    }
    let facts = facts(now, then, &masters);
    Some(Found { masters, letters, pairs, pair_count, facts })
}

/// How a side is spelled for comparing: groups in one way, a letter by its name in the font.
fn side(raw: &str, renamed: &HashMap<&str, &str>, dir: Dir, position: Position) -> String {
    match Side::from_stored(raw) {
        Side::Glyph(name) => renamed.get(name.as_str()).map_or(name.clone(), |here| (*here).to_string()),
        group => group.stored(dir.direction(), position),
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
                    let left = side(&first.first, names, dir, Position::First);
                    for (second, value) in &first.seconds {
                        out.entry((left.clone(), side(second, names, dir, Position::Second))).or_insert(*value);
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
    let mut pairs: Vec<Pair> = off.into_iter().map(|((dir, first, second), values)| Pair { dir, first, second, values, lacks: false }).collect();
    let count = pairs.len();
    pairs.sort_by(|a, b| b.off().total_cmp(&a.off()));
    pairs.truncate(MAX_PAIRS);
    for pair in &mut pairs {
        let sides = [Side::from_stored(&pair.first), Side::from_stored(&pair.second)];
        pair.lacks = pair.values.iter().any(|v| v.then.is_some()) && lacking(now, sides.each_ref()).next().is_some();
    }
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

/// What a [`Fact`] says of the file of a style, in English.
pub const EXPORTED: &str = "exported";
pub const NOT_EXPORTED: &str = "not exported";

fn facts(now: &Font, then: &Font, masters: &[(String, String)]) -> Vec<Fact> {
    let mut out: Vec<Fact> = Vec::new();
    let mut add_at = |about: About, (what, at): (String, Option<String>), then: Option<String>, now: Option<String>| {
        if then != now && out.len() < MAX_FACTS {
            out.push(Fact { about, what, at, then, now });
        }
    };
    let mut add = |about: About, what: String, then: Option<String>, now: Option<String>| add_at(about, (what, None), then, now);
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
                add_at(About::Height, (def.kind.clone(), Some(now.master_name(a).to_string())), text(y), text(x));
            }
        }
    }
    let mut add = |about: About, what: String, then: Option<String>, now: Option<String>| add_at(about, (what, None), then, now);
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
        let file = |i: &Instance| Some(if i.exports { EXPORTED } else { NOT_EXPORTED }.to_string());
        add(About::Style, short(&new.name), file(old), file(new));
        // A compiled font can count its axes in other units.
        if now.axes[..] == then.axes[..] {
            let place = |font: &Font, i: &Instance| {
                let at = |(n, axis): (usize, &Axis)| format!("{} {}", axis.tag, crate::places::kit::number(i.location.design(&font.axes, n)));
                Some(font.axes.iter().enumerate().map(at).collect::<Vec<String>>().join(", "))
            };
            add(About::Style, short(&new.name), place(then, old), place(now, new));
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
    use glyphcraft_model::{Component, KernGroups, Layer, Shape};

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
        let found = compare(now, then, &GlyphData::new().unwrap(), &|_, _| true).unwrap();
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
        let axis = now.axes[0].id;
        style.location.set(axis, style.location.on(axis).unwrap() + 7.0);
        let facts = compare(&now, &then, &GlyphData::new().unwrap(), &|_, _| true).unwrap().facts;
        assert_eq!(facts.iter().map(|f| (f.about, f.what.as_str())).collect::<Vec<_>>(), [(About::Style, "Book"); 2]);
        assert_eq!((facts[0].then.as_deref(), facts[0].now.as_deref()), (Some("exported"), Some("not exported")));
    }

    #[test]
    fn every_way_to_differ_is_told_from_the_others() {
        let then = font();
        assert!(compare(&then, &then.clone(), &GlyphData::new().unwrap(), &|_, _| true).unwrap().is_empty());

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
    fn a_change_is_told_of_every_letter_built_on_it() {
        let mut then = font();
        let ids: Vec<String> = then.masters.iter().map(|m| m.id.clone()).collect();
        // Each made of the next, many deep, and the outermost first in the font.
        let names: Vec<String> = (0..20).map(|i| format!("deep{i}")).collect();
        for name in &names {
            then.add_glyph(name, vec![], 900.0).unwrap();
        }
        for (i, name) in names.iter().enumerate() {
            let part = names.get(i + 1).map_or("n", String::as_str);
            then.glyph_mut(name).unwrap().layers = ids
                .iter()
                .map(|id| Layer { shapes: vec![Shape::Component(Component::new(part, 0.0, 0.0))], ..Layer::new(id.as_str(), 900.0) })
                .collect();
        }
        let mut now = then.clone();
        nodes(&mut now, "n", 0, |n| n.x *= 1.5);
        let told = off(&now, &then).into_iter().filter(|(name, kind, _)| name.starts_with("deep") && *kind == Kind::Parts).count();
        assert_eq!(told, names.len());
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
        assert!(compare(&now, &then, &GlyphData::new().unwrap(), &|_, _| true).unwrap().pairs.is_empty());
        Arc::make_mut(&mut now.kerning).ltr.set(&bold, "public.kern1.n", "o", -35.0);
        Arc::make_mut(&mut now.kerning).rtl.set(&light, "o", "o", 90.0);
        let found = compare(&now, &then, &GlyphData::new().unwrap(), &|_, _| true).unwrap();
        let told: Vec<_> = found.pairs.iter().map(|p| (p.dir, p.first.as_str(), p.values[0].then, p.values[0].now)).collect();
        assert_eq!(told, [(Dir::Rtl, "o", None, Some(90.0)), (Dir::Ltr, "@MMK_L_n", Some(-20.0), Some(-35.0))], "the largest first");
    }

    #[test]
    fn a_comparison_can_be_stopped() {
        let font = font();
        assert_eq!(compare(&font, &font.clone(), &GlyphData::new().unwrap(), &|done, _| done < 2), None);
    }
}
