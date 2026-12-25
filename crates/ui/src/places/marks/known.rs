//! What Marks knows of the font: where marks sit on letters (the anchors), which letters lack a place their kin have, and
//! where a new one would go.
//!
//! It is one general rule for every script: a mark whose anchor is `_top` sits on a letter, or on another mark, whose
//! anchor is `top`. [`Known`] is read once per change of the font and stays as it was while a place is dragged;
//! [`live`] reads the one letter that moves.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{Affine, Point};
use glyphcraft_engine::compile::PassedAnchors;
use glyphcraft_engine::components::default_anchors::{default_anchor_names, mark_line, usual_place};
use glyphcraft_engine::components::propagate::{effective_anchors_for_master_with, effective_anchors_with};
use glyphcraft_engine::components::{AnchorSource, EffectiveAnchor};
use glyphcraft_model::glyphdata::{GlyphData, SubCategory};
use glyphcraft_model::{Font, Shape};

use super::for_marks;
use super::ready::{apart, general, pictures_marks};
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::{Entry, Kind, Order};
use crate::places::shared::store::Drawn;
use crate::places::shared::weights::Weight;

/// Most places read of one letter.
const MAX_SPOTS: usize = 64;
/// Most letters a proposal is taken from, and the least that make a rule.
const DONORS: usize = 24;
const RULE: usize = 3;
/// Most letters listed as lacking a place.
const MAX_LACKING: usize = 2_000;
/// A place that no table names belongs on a letter when this part of its kin have it.
const MOST: f64 = 0.6;
/// Most parts of a letter looked at for marks.
const MAX_WITHIN: usize = 32;

/// A place on a letter where marks sit, or the place a mark sits by (its name begins with `_`).
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub name: Arc<str>,
    pub x: f64,
    pub y: f64,
    /// The part it comes from; `None` for the letter's own.
    pub from: Option<Arc<str>>,
}

/// A glyph and how far it is moved from the origin.
#[derive(Clone, Debug, PartialEq)]
pub struct Put {
    pub name: Arc<str>,
    pub dx: f64,
    pub dy: f64,
}

impl Put {
    pub fn new(name: &Arc<str>, dx: f64, dy: f64) -> Put {
        Put { name: Arc::clone(name), dx, dy }
    }
}

/// The places at a weight out of those at its masters: each master gives its part, and a place one of them lacks is
/// none.
fn blend(weight: &Weight, of: impl Fn(&str) -> Vec<EffectiveAnchor>) -> Vec<Spot> {
    let mut out: Vec<Spot> = Vec::new();
    for (i, (master, part)) in weight.blend.iter().filter(|(_, part)| part.abs() > 1e-4).enumerate() {
        let here = of(master);
        if i == 0 {
            out = here
                .into_iter()
                .filter(|a| a.x.is_finite() && a.y.is_finite())
                .take(MAX_SPOTS)
                .map(|a| Spot {
                    name: a.name.as_str().into(),
                    x: a.x * part,
                    y: a.y * part,
                    from: match a.source {
                        AnchorSource::Own => None,
                        AnchorSource::Component { base, .. } => Some(base.as_str().into()),
                    },
                })
                .collect();
        } else {
            out.retain_mut(|spot| match here.iter().find(|a| a.name == *spot.name && a.x.is_finite() && a.y.is_finite()) {
                Some(a) => {
                    spot.x += a.x * part;
                    spot.y += a.y * part;
                    true
                }
                None => false,
            });
        }
    }
    out
}

/// The places of one letter as the font has them now.
pub fn live(font: &Font, data: &GlyphData, weight: &Weight, glyph: &str) -> Vec<Spot> {
    blend(weight, |master| effective_anchors_with(font, Some(data), glyph, master).unwrap_or_default())
}

/// The place a mark with the places `mark` sits by at the place `at`: `_top_2` at `top_2`, else `_top`.
pub fn partner<'s>(mark: &'s [Spot], at: &str) -> Option<&'s Spot> {
    if at.starts_with('_') {
        return None;
    }
    let named = |name: &str| mark.iter().find(|s| s.name.strip_prefix('_') == Some(name));
    named(at).or_else(|| at.rsplit_once('_').filter(|(plain, _)| !plain.is_empty()).and_then(|(plain, _)| named(plain)))
}

/// The name of a place without the part of a ligature it is for, and that part: `top_2` is `top` of the second.
pub fn part_of(at: &str) -> (&str, Option<usize>) {
    let numbered = at.rsplit_once('_').filter(|(plain, part)| !plain.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    match numbered.and_then(|(plain, part)| Some((plain, part.parse().ok()?))) {
        Some((plain, part)) => (plain, Some(part)),
        None => (at, None),
    }
}

/// The places on a letter with the places `base` where a mark with the places `mark` sits: the first that takes it, and the
/// same one on every other part of a ligature, by their numbers.
pub fn shared(base: &[Spot], mark: &[Spot]) -> Vec<Arc<str>> {
    let takes = |spot: &&Spot| partner(mark, &spot.name).is_some();
    let Some(first) = base.iter().find(takes) else { return Vec::new() };
    let plain = part_of(&first.name).0;
    let mut out: Vec<Arc<str>> = base.iter().filter(|s| part_of(&s.name).0 == plain).filter(takes).map(|s| Arc::clone(&s.name)).collect();
    out.sort_by_key(|at| part_of(at).1);
    out.dedup();
    out
}

/// The one of `places` on the part `part` of a ligature, else the first.
pub fn at_part(places: &[Arc<str>], part: Option<usize>) -> Option<&Arc<str>> {
    places.iter().find(|at| part_of(at).1 == part).or_else(|| places.first())
}

/// `mark` where it sits on `base` at the place `at`; `None` when either has no such place.
pub fn put_on(base: &str, mark: &Arc<str>, at: &str, spots: Spots<'_>) -> Option<Put> {
    let spot = spots(base).into_iter().find(|s| *s.name == *at)?;
    let own = spots(mark);
    let by = partner(&own, at)?;
    Some(Put::new(mark, spot.x - by.x, spot.y - by.y))
}

/// The places of a glyph at one weight, in one state of the font.
pub type Spots<'a> = &'a dyn Fn(&str) -> Vec<Spot>;

/// `names`, a letter and its marks in the order they are written, each mark where it sits: on the mark before it if that
/// has the place, else on the letter. `None` when one of them has nowhere to sit.
pub fn compose_by(names: &[Arc<str>], spots: Spots<'_>) -> Option<Vec<Put>> {
    let (first, marks) = names.split_first()?;
    // The places that are free.
    let mut free = spots(first);
    let mut out = vec![Put::new(first, 0.0, 0.0)];
    for mark in marks {
        let own = spots(mark);
        let (dx, dy) = free.iter().find_map(|spot| partner(&own, &spot.name).map(|by| (spot.x - by.x, spot.y - by.y)))?;
        // What sits next at this place sits on this mark.
        for next in own.iter().filter(|s| !s.name.starts_with('_')) {
            let moved = Spot { x: next.x + dx, y: next.y + dy, ..next.clone() };
            match free.iter_mut().find(|s| s.name == next.name) {
                Some(spot) => *spot = moved,
                None => free.push(moved),
            }
        }
        out.push(Put::new(mark, dx, dy));
    }
    Some(out)
}

/// Letters may carry marks.
fn carries(kind: Kind) -> bool {
    matches!(kind, Kind::Upper | Kind::Lower | Kind::Letter | Kind::Alternate)
}

/// Han, kana and Hangul syllables, of which a font may have tens of thousands, take no marks.
fn markless(code: Option<u32>) -> bool {
    code.is_some_and(|c| matches!(c, 0x2E80..=0xA4CF | 0xAC00..=0xD7FF | 0xF900..=0xFAFF | 0x1_B000..=0x1_B16F | 0x2_0000..=0x3_FFFF))
}

/// The font as Marks reads it.
pub struct Known {
    pub font: Arc<Font>,
    pub data: Arc<GlyphData>,
    pub order: Rc<Order>,
    /// The anchors in each drawing, those of a letter's parts among them.
    masters: HashMap<String, HashMap<String, Vec<EffectiveAnchor>>>,
    /// Which letters keep the anchors of their parts in the font that is built. A UFO passes on none unless it says so.
    passed: HashMap<String, PassedAnchors>,
    /// The marks that go into the files, in the order of the list.
    pub marks: Vec<Arc<str>>,
    /// The script of each mark that goes on the letters of one script only.
    bound: HashMap<Arc<str>, String>,
    /// The ligatures with a place for marks on a part of theirs, in the order of the list.
    pub parted: Vec<Arc<str>>,
}

/// Of one kind and script: how many letters have a place, and which lack it.
type Group = (usize, Vec<Arc<str>>);

impl Known {
    pub fn read(doc: &Doc, data: Arc<GlyphData>) -> Known {
        let font = Arc::clone(&doc.font);
        let mut masters = HashMap::with_capacity(font.masters.len());
        for master in font.masters.iter() {
            let anchors = effective_anchors_for_master_with(&font, Some(&*data), &master.id).map(|m| m.anchors).unwrap_or_default();
            masters.insert(master.id.clone(), anchors);
        }
        let passed: HashMap<String, PassedAnchors> = font.masters.iter().map(|m| (m.id.clone(), PassedAnchors::of(&font, &m.id))).collect();
        let exports = |name: &str| font.glyph(name).is_some_and(|g| g.export);
        let marks = doc.order.entries.iter().filter(|e| e.kind == Kind::Mark && exports(&e.name)).map(|e| Arc::clone(&e.name)).collect();
        let mut known = Known { data, order: Rc::clone(&doc.order), masters, passed, marks, bound: HashMap::new(), parted: Vec::new(), font };
        known.bound = known.marks.iter().filter_map(|m| Some((Arc::clone(m), known.belongs(m)?))).collect();
        let parted = |name: &str| {
            let mut anchors = known.masters.values().filter_map(|drawn| drawn.get(name)).flatten();
            anchors.any(|a| for_marks(&a.name) && part_of(&a.name).1.is_some())
        };
        known.parted = known.order.entries.iter().filter(|e| known.letter(e) && parted(&e.name)).map(|e| Arc::clone(&e.name)).collect();
        known
    }

    /// Font units per em, at least 1.
    pub fn em(&self) -> f64 {
        f64::from(self.font.units_per_em.max(1))
    }

    fn anchors(&self, master: &str, glyph: &str) -> &[EffectiveAnchor] {
        self.masters.get(master).and_then(|m| m.get(glyph)).map(Vec::as_slice).unwrap_or_default()
    }

    /// The anchors of a glyph in a drawing that the font which is built has too.
    fn exported(&self, master: &str, glyph: &str) -> impl Iterator<Item = &EffectiveAnchor> {
        let all = self.passed.get(master).is_none_or(|p| p.reach(glyph));
        self.anchors(master, glyph).iter().filter(move |a| all || a.source == AnchorSource::Own)
    }

    /// The places of a letter at a weight, those of its parts among them, which may not be in the font that is built.
    pub fn spots(&self, weight: &Weight, glyph: &str) -> Vec<Spot> {
        blend(weight, |master| self.anchors(master, glyph).to_vec())
    }

    /// The names of the places a glyph has in any drawing, as the font that is built has them.
    pub fn places(&self, glyph: &str) -> HashSet<Arc<str>> {
        self.masters.keys().flat_map(|m| self.exported(m, glyph)).map(|a| Arc::from(a.name.as_str())).collect()
    }

    fn exported_spots(&self, weight: &Weight, glyph: &str) -> Vec<Spot> {
        blend(weight, |master| self.exported(master, glyph).cloned().collect())
    }

    /// [`shared`] of two glyphs as a line of text is set.
    pub fn places_on(&self, weight: &Weight, base: &str, mark: &str) -> Vec<Arc<str>> {
        shared(&self.exported_spots(weight, base), &self.exported_spots(weight, mark))
    }

    /// Whether `glyph` has a drawing without the place `at`.
    pub fn lacks(&self, glyph: &str, at: &str) -> bool {
        let Some(drawn) = self.font.glyph(glyph) else { return false };
        self.font.masters.iter().any(|m| drawn.layer(&m.id).is_some() && !self.exported(&m.id, glyph).any(|a| a.name == at))
    }

    /// The places the parts of the ligature `glyph` usually have under the plain name `plain`.
    pub fn usual_parts(&self, glyph: &str, plain: &str) -> Vec<Arc<str>> {
        let names = default_anchor_names(&self.font, &self.data, glyph);
        names.iter().filter(|n| matches!(part_of(n), (p, Some(_)) if p == plain)).map(|n| Arc::from(n.as_str())).collect()
    }

    /// [`compose_by`] as a letter is built of parts, which have the places of their own parts in any font.
    pub fn assemble(&self, weight: &Weight, names: &[Arc<str>]) -> Option<Vec<Put>> {
        compose_by(names, &|glyph| self.spots(weight, glyph))
    }

    /// Whether marks can sit on `e` and it has none: also a letter drawn as a copy of another, as Cyrillic а of Latin a.
    /// A form is one of a letter, not of a figure or a mark, and a character that only shows a mark is none.
    pub fn letter(&self, e: &Entry) -> bool {
        let whole = e.code.map_or(e.base == e.name, |c| apart(&self.data, c).is_none());
        let form = || e.name.split_once('.').and_then(|(stem, _)| self.order.entry(stem)).is_none_or(|s| carries(s.kind.plain()));
        carries(e.kind.plain()) && whole && !markless(e.code) && !e.code.is_some_and(pictures_marks) && (e.kind != Kind::Alternate || form())
    }

    pub fn is_mark(&self, glyph: &str) -> bool {
        self.order.entry(glyph).is_some_and(|e| e.kind == Kind::Mark)
    }

    /// The script a mark belongs to; `None` for one that no script owns, also for a form of it (`acutecomb.case`).
    fn belongs(&self, mark: &str) -> Option<String> {
        let code = |name: &str| self.order.entry(name).and_then(|e| e.code);
        let code = code(mark).or_else(|| mark.split(['.', '_']).next().and_then(code));
        if code.is_some_and(general) { None } else { self.script(mark).or_else(|| self.script_of_code(code?)) }
    }

    /// The script whose letters alone take the mark `mark`; `None` when it goes on any.
    pub fn bound(&self, mark: &str) -> Option<&String> {
        self.bound.get(mark)
    }

    /// How a mark behaves in a line: it stands on a letter, beside it, or is only the picture of an accent.
    fn sub_category(&self, mark: &str) -> Option<SubCategory> {
        let codes = self.font.glyph(mark).map(|g| g.unicodes.as_slice()).unwrap_or_default();
        self.data.lookup(mark, codes).sub_category.map(|s| s.value)
    }

    /// Whether `mark` takes no room of its own, so that it needs a place on a letter.
    pub fn stands_on(&self, mark: &str) -> bool {
        self.order.entry(mark).is_some_and(|e| e.kind == Kind::Mark)
            && matches!(self.sub_category(mark), Some(SubCategory::Nonspacing | SubCategory::Enclosing))
    }

    /// Whether `mark` is typed after a letter: not the sign of an accent that stands alone.
    pub fn typed_after(&self, mark: &str) -> bool {
        self.sub_category(mark) != Some(SubCategory::Spacing)
    }

    /// The script a glyph belongs to; `None` for what every script uses.
    pub fn script(&self, glyph: &str) -> Option<String> {
        let g = self.font.glyph(glyph)?;
        if let Some(script) = &g.info.script {
            return Some(script.clone());
        }
        let known = self.data.lookup(glyph, &g.unicodes).script.map(|s| s.value);
        known.or_else(|| self.script_of_code(*g.unicodes.first()?))
    }

    /// The script Unicode gives a character, for one the glyph data does not list; `None` for what several scripts use.
    fn script_of_code(&self, code: u32) -> Option<String> {
        self.data.unicode_script(code).filter(|s| !matches!(*s, "Common" | "Inherited" | "Unknown"))?;
        self.data.script_for_code_point(code).map(str::to_string)
    }

    /// Whether most of `letters` that have places have one marks sit at under a name of the font's own (`UCtop`): they
    /// do not lack the usual one.
    fn named_otherwise(&self, letters: &[Arc<str>], sat: &HashSet<Arc<str>>) -> bool {
        let (mut with, mut own) = (0, 0);
        for letter in letters {
            let places = self.places(letter);
            if places.is_empty() {
                continue;
            }
            with += 1;
            let usual = default_anchor_names(&self.font, &self.data, letter);
            own += usize::from(places.iter().any(|p| sat.contains(p) && !usual.iter().any(|u| *u == **p)));
        }
        own * 2 > with
    }

    /// The letters that lack the place `at` in one of their drawings though their kin have it: letters the usual places
    /// are meant for, or of whose kind and script most have it. Letters whose marks sit at a place the font calls otherwise
    /// lack nothing.
    pub fn lacking(&self, at: &str, script: Option<&String>) -> Vec<Arc<str>> {
        let mut out = Vec::new();
        if at.starts_with('_') {
            return out;
        }
        // By kind and script: how many have it, and which lack it.
        let mut groups: HashMap<(Kind, Option<String>), Group> = HashMap::new();
        for e in self.order.entries.iter().filter(|e| self.letter(e)) {
            let own = self.script(&e.name);
            if script.is_some() && own.as_ref() != script {
                continue;
            }
            let Some(glyph) = self.font.glyph(&e.name).filter(|g| g.export && g.layers.iter().any(|l| !l.shapes.is_empty())) else { continue };
            let lacks = self.lacks(&glyph.name, at);
            let group = groups.entry((e.kind.plain(), own)).or_default();
            if lacks { group.1.push(Arc::clone(&e.name)) } else { group.0 += 1 }
        }
        let sat: HashSet<Arc<str>> = self.marks.iter().flat_map(|m| self.places(m)).filter_map(|n| n.strip_prefix('_').map(Arc::from)).collect();
        for (having, lack) in groups.into_values() {
            let most = having as f64 >= MOST * (having + lack.len()) as f64;
            if !most && self.named_otherwise(&lack, &sat) {
                continue;
            }
            let usual = |n: &str| default_anchor_names(&self.font, &self.data, n).iter().any(|d| d == at);
            out.extend(lack.into_iter().filter(|n| (most && having >= RULE) || usual(n)));
        }
        out.sort_by_key(|n| self.order.at.get(n).copied());
        out.truncate(MAX_LACKING);
        out
    }

    /// Where the place `at` would stand on `glyph` in `master`: where one of its parts has it; a place at the side of a
    /// letter with an accent, where it would stand on the letter alone; else as on the letters of its kind and script that
    /// have it, of marks those drawn over the same height; else where the usual places go. `rules` keeps what was worked
    /// out for the kind.
    pub fn proposal(&self, rules: &mut Rules, master: &str, glyph: &str, at: &str) -> (f64, f64) {
        self.proposal_at(rules, master, glyph, at, 0)
    }

    /// The first part of `glyph` in `master` when it is a letter with marks on it, and how it is placed.
    fn under(&self, master: &str, glyph: &str) -> Option<(&str, Affine)> {
        let layer = self.font.glyph(glyph)?.layer(master)?;
        let mut parts = layer.shapes.iter().map(|s| match s {
            Shape::Component(c) => Some(c),
            _ => None,
        });
        let first = parts.next()??;
        let rest: Option<Vec<_>> = parts.collect();
        let marks = rest.is_some_and(|r| !r.is_empty() && r.iter().all(|c| self.is_mark(&c.glyph)));
        (marks && !self.is_mark(&first.glyph)).then(|| (first.glyph.as_str(), first.affine()))
    }

    fn proposal_at(&self, rules: &mut Rules, master: &str, glyph: &str, at: &str, depth: usize) -> (f64, f64) {
        if let Some(a) = self.anchors(master, glyph).iter().find(|a| a.name == at && a.x.is_finite() && a.y.is_finite()) {
            return (a.x, a.y);
        }
        // What stands above or below goes by the marks that are there already.
        let side = !at.starts_with('_') && !["top", "bottom"].contains(&at.split('_').next().unwrap_or(at));
        if side
            && depth < MAX_WITHIN
            && let Some((letter, placed)) = self.under(master, glyph)
        {
            let (x, y) = self.proposal_at(rules, master, letter, at, depth + 1);
            let there = placed * Point::new(x, y);
            return (there.x.round(), there.y.round());
        }
        // The height a mark was drawn over: those for capitals sit higher than the others.
        let line = |name: &str| at.starts_with('_').then(|| mark_line(&self.font, &self.data, name, master)).flatten().map(|y| y.round() as i64);
        let over = line(glyph);
        let kind = self.order.entry(glyph).map(|e| e.kind.plain());
        let script = self.script(glyph);
        let drawn = |name: &str| self.font.glyph(name).and_then(|g| Drawn::of(&self.font, g, master).bounds);
        let rule = rules.0.entry((master.to_string(), at.to_string(), kind, script.clone(), over)).or_insert_with(|| {
            let kin = self.order.entries.iter().filter(|e| Some(e.kind) == kind && *e.name != *glyph && self.script(&e.name) == script);
            let having = kin
                .filter(|e| line(&e.name) == over)
                .filter_map(|e| self.anchors(master, &e.name).iter().find(|a| a.name == at).map(|a| (e, a.x, a.y)));
            let seen: Vec<_> = having.filter_map(|(e, x, y)| drawn(&e.name).map(|b| (b, x, y))).take(DONORS).collect();
            if seen.len() < RULE {
                return None;
            }
            let across: Vec<_> = seen.iter().map(|(b, x, _)| (b.x0, b.x1, *x)).collect();
            let up: Vec<_> = seen.iter().map(|(b, _, y)| (b.y0, b.y1, *y)).collect();
            Some((Rule::of(&across, &[Edge::Middle, Edge::High, Edge::Low])?, Rule::of(&up, &[Edge::Fixed, Edge::High, Edge::Low, Edge::Middle])?))
        });
        let bounds = drawn(glyph);
        if let (Some((across, up)), Some(b)) = (rule.as_ref(), bounds) {
            return (across.at(b.x0, b.x1).round(), up.at(b.y0, b.y1).round());
        }
        let layer = self.font.glyph(glyph).and_then(|g| g.layer(master));
        if let Some((x, y)) = usual_place(&self.font, &self.data, glyph, master, at) {
            return (x.round(), y.round());
        }
        let below = at.trim_start_matches('_').starts_with("bottom");
        match bounds {
            Some(b) => (((b.x0 + b.x1) / 2.0).round(), if below { b.y0 } else { b.y1 }.round()),
            None => (layer.map_or(0.0, |l| l.width / 2.0).round(), 0.0),
        }
    }
}

/// What a coordinate goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    /// The same number on every letter.
    Fixed,
    Low,
    Middle,
    High,
}

impl Edge {
    fn of(self, low: f64, high: f64) -> f64 {
        match self {
            Edge::Fixed => 0.0,
            Edge::Low => low,
            Edge::Middle => (low + high) / 2.0,
            Edge::High => high,
        }
    }
}

/// How a coordinate of a place follows from the outline of its letter.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rule {
    edge: Edge,
    off: f64,
}

/// The middle one of `values`.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

impl Rule {
    /// The rule `seen` (low edge, high edge, the place) keeps to best: the edge the place has the steadiest distance
    /// from; of equally steady ones the first of `edges`.
    fn of(seen: &[(f64, f64, f64)], edges: &[Edge]) -> Option<Rule> {
        let mut best: Option<(f64, Rule)> = None;
        for edge in edges {
            let offs = || seen.iter().map(|(low, high, at)| at - edge.of(*low, *high));
            let off = median(offs().collect())?;
            let spread = median(offs().map(|o| (o - off).abs()).collect())?;
            if best.is_none_or(|(least, _)| spread < least - 1e-6) {
                best = Some((spread, Rule { edge: *edge, off }));
            }
        }
        best.map(|(_, rule)| rule)
    }

    fn at(self, low: f64, high: f64) -> f64 {
        self.edge.of(low, high) + self.off
    }
}

type Kin = (String, String, Option<Kind>, Option<String>, Option<i64>);

/// The rules worked out for one command: by master, place, kind, script and the height a mark was drawn over.
#[derive(Default)]
pub struct Rules(HashMap<Kin, Option<(Rule, Rule)>>);

/// Keeps [`Known`] by the font.
#[derive(Default)]
pub struct Keeper {
    known: Option<(u64, Rc<Known>)>,
}

impl Keeper {
    /// What was known last.
    pub fn last(&self) -> Option<&Rc<Known>> {
        self.known.as_ref().map(|(_, known)| known)
    }

    /// What is known of the font; while a change is open (`moving`), what was known before it. `None` only when the
    /// glyph data cannot be read.
    pub fn get(&mut self, cx: &PlaceCx<'_>, moving: bool) -> Option<Rc<Known>> {
        let doc = &cx.view.doc;
        if let Some((id, known)) = &self.known
            && *id == doc.id
            && (moving || Arc::ptr_eq(&known.font, &doc.font))
        {
            return Some(Rc::clone(known));
        }
        let data = cx.app.session.glyph_data().ok()?;
        let known = Rc::new(Known::read(doc, data));
        self.known = Some((doc.id, Rc::clone(&known)));
        Some(known)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_goes_by_the_edge_it_keeps_its_distance_from() {
        // 40 beyond the right edge, whatever the width; at one height, whatever the letter's.
        let across = [(50.0, 400.0, 440.0), (20.0, 700.0, 740.0), (80.0, 300.0, 340.0)];
        let up = [(0.0, 500.0, 700.0), (-10.0, 640.0, 700.0), (0.0, 510.0, 702.0)];
        let all = [Edge::Middle, Edge::High, Edge::Low];
        let x = Rule::of(&across, &all).unwrap_or(Rule { edge: Edge::Low, off: 0.0 });
        assert_eq!((x.edge, x.at(10.0, 200.0)), (Edge::High, 240.0));
        let y = Rule::of(&up, &[Edge::Fixed, Edge::High]).unwrap_or(Rule { edge: Edge::Low, off: 0.0 });
        assert_eq!((y.edge, y.at(0.0, 900.0)), (Edge::Fixed, 700.0));
        assert_eq!(Rule::of(&[], &all), None);
    }

    #[test]
    fn a_numbered_place_takes_the_marks_of_the_plain_one() {
        let spot = |name: &str| Spot { name: name.into(), x: 0.0, y: 0.0, from: None };
        let mark = [spot("_top"), spot("top")];
        assert_eq!(partner(&mark, "top_2").map(|s| &*s.name), Some("_top"));
        assert_eq!(partner(&mark, "bottom"), None);
        assert_eq!(partner(&mark, "_top"), None, "a mark's own place takes none");
    }

    #[test]
    fn a_mark_sits_at_the_same_place_on_every_part_of_a_ligature() {
        let spots = |names: &[&str]| names.iter().map(|name| Spot { name: (*name).into(), x: 0.0, y: 0.0, from: None }).collect::<Vec<_>>();
        let on = |base: &[&str], mark: &[&str]| shared(&spots(base), &spots(mark)).iter().map(|at| at.to_string()).collect::<Vec<_>>();
        let ligature = ["bottom_1", "top_2", "top_10", "top_1", "caret_1"];
        assert_eq!(on(&ligature, &["_top"]), ["top_1", "top_2", "top_10"]);
        assert_eq!(on(&ligature, &["_bottom"]), ["bottom_1"]);
        assert_eq!(on(&ligature, &["_top_2"]), ["top_2"], "a mark for one part alone");
        assert_eq!(on(&["top", "bottom", "top_viet"], &["_top", "_bottom"]), ["top"], "one place on a letter, as in a line");
        assert_eq!(on(&["top"], &["_ogonek"]), [""; 0]);
        let places = shared(&spots(&ligature), &spots(&["_top"]));
        assert_eq!(at_part(&places, Some(2)).map(|at| &**at), Some("top_2"));
        assert_eq!(at_part(&places, Some(7)).map(|at| &**at), Some("top_1"), "a part it does not have");
    }
}
