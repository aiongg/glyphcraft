//! What Marks knows of the font: where marks sit on letters (the anchors), which marks sit where, which letters lack a
//! place their kin have, and who is made of whom.
//!
//! It is one general rule for every script: a mark whose anchor is `_top` sits on a letter, or on another mark, whose
//! anchor is `top`. [`Known`] is read once per change of the font and stays as it was while a place is dragged;
//! [`live`] reads the one letter that moves.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::components::default_anchors::{default_anchor_names, default_anchors};
use glyphcraft_engine::components::marks::listed_marks;
use glyphcraft_engine::components::propagate::{effective_anchors_for_master_with, effective_anchors_with};
use glyphcraft_engine::components::{AnchorSource, EffectiveAnchor};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Shape};

use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::{Kind, Order};
use crate::places::shared::store::Drawn;
use crate::places::shared::weights::Weight;

/// Most places read of one letter.
const MAX_SPOTS: usize = 64;
/// Most letters a proposal is taken from, and the least that make a rule.
const DONORS: usize = 24;
const RULE: usize = 3;
/// Most letters listed as lacking a place, and as made of a letter.
const MAX_LACKING: usize = 2_000;
const MAX_FOLLOWING: usize = 4_000;
/// A place that no table names belongs on a letter when this part of its kin have it.
const MOST: f64 = 0.6;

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
    masters: HashMap<String, HashMap<String, Vec<EffectiveAnchor>>>,
    /// The marks that go into the files, in the order of the list.
    pub marks: Vec<Arc<str>>,
    users: HashMap<Arc<str>, Vec<Arc<str>>>,
}

impl Known {
    pub fn read(doc: &Doc, data: Arc<GlyphData>) -> Known {
        let font = Arc::clone(&doc.font);
        let mut masters = HashMap::with_capacity(font.masters.len());
        for master in font.masters.iter() {
            let anchors = effective_anchors_for_master_with(&font, Some(&*data), &master.id).map(|m| m.anchors).unwrap_or_default();
            masters.insert(master.id.clone(), anchors);
        }
        let exports = |name: &str| font.glyph(name).is_some_and(|g| g.export);
        let marks = doc.order.entries.iter().filter(|e| e.kind == Kind::Mark && exports(&e.name)).map(|e| Arc::clone(&e.name)).collect();
        let mut users: HashMap<Arc<str>, Vec<Arc<str>>> = HashMap::new();
        for glyph in font.glyphs.iter() {
            let mut seen: HashSet<&str> = HashSet::new();
            for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
                if let Shape::Component(c) = shape
                    && seen.insert(c.glyph.as_str())
                {
                    users.entry(c.glyph.as_str().into()).or_default().push(glyph.name.as_str().into());
                }
            }
        }
        Known { data, order: Rc::clone(&doc.order), masters, marks, users, font }
    }

    fn anchors(&self, master: &str, glyph: &str) -> &[EffectiveAnchor] {
        self.masters.get(master).and_then(|m| m.get(glyph)).map(Vec::as_slice).unwrap_or_default()
    }

    /// The places of a letter at a weight.
    pub fn spots(&self, weight: &Weight, glyph: &str) -> Vec<Spot> {
        blend(weight, |master| self.anchors(master, glyph).to_vec())
    }

    /// The names of the places a glyph has in any drawing.
    pub fn places(&self, glyph: &str) -> HashSet<Arc<str>> {
        self.masters.values().filter_map(|m| m.get(glyph)).flatten().map(|a| Arc::from(a.name.as_str())).collect()
    }

    /// The marks that sit at the place `at` of `glyph`, each moved so that its own place lies at the origin. Of a mark
    /// and its form for capitals only the one for this letter is given.
    pub fn sitting(&self, weight: &Weight, glyph: &str, at: &str) -> Vec<Put> {
        let listed = listed_marks(&self.data, glyph);
        let here: Vec<Put> = self
            .marks
            .iter()
            .filter(|m| &***m != glyph && listed.as_ref().is_none_or(|l| l.iter().any(|n| **n == ***m)))
            .filter_map(|m| partner(&self.spots(weight, m), at).map(|s| Put { name: Arc::clone(m), dx: -s.x, dy: -s.y }))
            .collect();
        let upper = self.order.entry(glyph).is_some_and(|e| e.kind.plain() == Kind::Upper);
        let names: HashSet<Arc<str>> = here.iter().map(|p| Arc::clone(&p.name)).collect();
        here.into_iter()
            .filter(|p| match p.name.strip_suffix(".case") {
                Some(plain) => upper || !names.contains(plain),
                None => !(upper && names.contains(format!("{}.case", p.name).as_str())),
            })
            .collect()
    }

    /// `names`, a letter and its marks in the order they are written, each mark where it sits: on the mark before it if
    /// that has the place, else on the letter. `None` when one of them has nowhere to sit.
    pub fn compose(&self, weight: &Weight, names: &[Arc<str>]) -> Option<Vec<Put>> {
        let (first, marks) = names.split_first()?;
        let mut free = self.spots(weight, first);
        let mut out = vec![Put { name: Arc::clone(first), dx: 0.0, dy: 0.0 }];
        for mark in marks {
            let own = self.spots(weight, mark);
            let (at, by) = free.iter().find_map(|spot| partner(&own, &spot.name).map(|by| (spot, by)))?;
            let (dx, dy) = (at.x - by.x, at.y - by.y);
            // What sits next at this place sits on this mark.
            for next in own.iter().filter(|s| !s.name.starts_with('_')) {
                let moved = Spot { x: next.x + dx, y: next.y + dy, ..next.clone() };
                match free.iter_mut().find(|s| s.name == next.name) {
                    Some(spot) => *spot = moved,
                    None => free.push(moved),
                }
            }
            out.push(Put { name: Arc::clone(mark), dx, dy });
        }
        Some(out)
    }

    /// Every glyph that has `name` as a part, also inside another part.
    pub fn following(&self, name: &str) -> Vec<Arc<str>> {
        let mut seen: HashSet<Arc<str>> = HashSet::from([Arc::from(name)]);
        let mut queue: VecDeque<Arc<str>> = VecDeque::from([Arc::from(name)]);
        let mut out = Vec::new();
        while let Some(at) = queue.pop_front() {
            for user in self.users.get(&at).into_iter().flatten() {
                if out.len() >= MAX_FOLLOWING {
                    return out;
                }
                if seen.insert(Arc::clone(user)) {
                    out.push(Arc::clone(user));
                    queue.push_back(Arc::clone(user));
                }
            }
        }
        out
    }

    /// A letter that has the place `at`, to show a mark on; of the script of the mark's code if there is one.
    pub fn carrier(&self, mark: &str, at: &str) -> Option<Arc<str>> {
        let script = self.script(mark);
        let has = |e: &&crate::places::shared::order::Entry| {
            carries(e.kind)
                && e.base == e.name
                && !markless(e.code)
                && self.masters.values().any(|m| m.get(&*e.name).is_some_and(|l| l.iter().any(|a| a.name == at)))
        };
        let lower = |e: &&crate::places::shared::order::Entry| e.kind != Kind::Upper;
        let entries = || self.order.entries.iter().filter(has);
        let same = || entries().filter(|e| script.is_some() && self.script(&e.name) == script);
        same().find(lower).or_else(|| same().next()).or_else(|| entries().find(lower)).or_else(|| entries().next()).map(|e| Arc::clone(&e.name))
    }

    /// The script a glyph belongs to; `None` for what every script uses.
    pub fn script(&self, glyph: &str) -> Option<String> {
        let g = self.font.glyph(glyph)?;
        if let Some(script) = &g.info.script {
            return Some(script.clone());
        }
        self.data.lookup(glyph, &g.unicodes).script.map(|s| s.value)
    }

    /// The names of the places a letter could be given: those marks of the font sit at, and the usual ones of the letter.
    pub fn places_for(&self, glyph: &str) -> Vec<Arc<str>> {
        let has: HashSet<&str> = self.masters.values().filter_map(|m| m.get(glyph)).flatten().map(|a| a.name.as_str()).collect();
        let mut out: Vec<Arc<str>> = default_anchor_names(&self.font, &self.data, glyph).iter().map(|n| Arc::from(n.as_str())).collect();
        let mark = self.order.entry(glyph).is_some_and(|e| e.kind == Kind::Mark);
        for name in self.masters.values().flat_map(|m| self.marks.iter().filter_map(move |n| m.get(&**n))).flatten() {
            let name = if mark { Some(name.name.as_str()) } else { name.name.strip_prefix('_') };
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                out.push(name.into());
            }
        }
        let mut seen = HashSet::new();
        out.retain(|n| !has.contains(&**n) && seen.insert(Arc::clone(n)));
        out.truncate(MAX_SPOTS);
        out
    }

    /// The letters that lack the place `at` in one of their drawings though their kin have it: letters the usual places
    /// are meant for, or of whose kind and script most have it.
    pub fn lacking(&self, at: &str) -> Vec<Arc<str>> {
        let mut out = Vec::new();
        if at.starts_with('_') {
            return out;
        }
        // By kind and script: how many have it, and which lack it.
        let mut groups: HashMap<(Kind, Option<String>), (usize, Vec<Arc<str>>)> = HashMap::new();
        for e in self.order.entries.iter().filter(|e| carries(e.kind) && e.base == e.name && !markless(e.code)) {
            let Some(glyph) = self.font.glyph(&e.name).filter(|g| g.export && g.layers.iter().any(|l| !l.shapes.is_empty())) else { continue };
            let lacks = self.font.masters.iter().any(|m| glyph.layer(&m.id).is_some() && !self.anchors(&m.id, &e.name).iter().any(|a| a.name == at));
            let group = groups.entry((e.kind, self.script(&e.name))).or_default();
            if lacks { group.1.push(Arc::clone(&e.name)) } else { group.0 += 1 }
        }
        for (having, lack) in groups.into_values() {
            let most = having as f64 >= MOST * (having + lack.len()) as f64;
            let usual = |n: &str| default_anchor_names(&self.font, &self.data, n).iter().any(|d| d == at);
            out.extend(lack.into_iter().filter(|n| (most && having >= RULE) || usual(n)));
        }
        out.sort_by_key(|n| self.order.at.get(n).copied());
        out.truncate(MAX_LACKING);
        out
    }

    /// Where the place `at` would stand on `glyph` in `master`: as on the letters of its kind and script that have it,
    /// else where the usual places go. `rules` keeps what was worked out for the kind.
    pub fn proposal(&self, rules: &mut Rules, master: &str, glyph: &str, at: &str) -> (f64, f64) {
        let kind = self.order.entry(glyph).map(|e| e.kind.plain());
        let script = self.script(glyph);
        let drawn = |name: &str| self.font.glyph(name).and_then(|g| Drawn::of(&self.font, g, master).bounds);
        let rule = rules.0.entry((master.to_string(), at.to_string(), kind, script.clone())).or_insert_with(|| {
            let kin = self.order.entries.iter().filter(|e| Some(e.kind) == kind && *e.name != *glyph && self.script(&e.name) == script);
            let having = kin.filter_map(|e| self.anchors(master, &e.name).iter().find(|a| a.name == at).map(|a| (e, a.x, a.y)));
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
        let usual = layer.and_then(|l| default_anchors(&self.font, &self.data, glyph, &l.id).ok()).unwrap_or_default();
        if let Some(a) = usual.iter().find(|a| a.name == at) {
            return (a.x, a.y);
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

type Kin = (String, String, Option<Kind>, Option<String>);

/// The rules worked out for one command: by master, place, kind and script.
#[derive(Default)]
pub struct Rules(HashMap<Kin, Option<(Rule, Rule)>>);

/// Keeps [`Known`] by the font.
#[derive(Default)]
pub struct Keeper {
    known: Option<(u64, Rc<Known>)>,
}

impl Keeper {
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
}
