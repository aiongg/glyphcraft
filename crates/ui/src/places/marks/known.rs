//! What Marks knows of the font: where marks sit on letters (the anchors), which marks sit where, which letters lack a
//! place their kin have, and who is made of whom.
//!
//! It is one general rule for every script: a mark whose anchor is `_top` sits on a letter, or on another mark, whose
//! anchor is `top`. [`Known`] is read once per change of the font and stays as it was while a place is dragged;
//! [`live`] reads the one letter that moves.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash as _, Hasher as _};
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{Affine, Point};
use glyphcraft_engine::compile::PassedAnchors;
use glyphcraft_engine::components::default_anchors::{default_anchor_names, mark_line, usual_place};
use glyphcraft_engine::components::first_places::attaches_otherwise;
use glyphcraft_engine::components::marks::listed_marks;
use glyphcraft_engine::components::propagate::{effective_anchors_for_master_with, effective_anchors_with};
use glyphcraft_engine::components::{AnchorSource, EffectiveAnchor};
use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData, SubCategory};
use glyphcraft_model::{Font, Layer, Shape};

use super::ready::{apart, general, pictures_marks};
use super::shaped::stem;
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
/// Most letters listed as lacking a place, and as made of a letter.
const MAX_LACKING: usize = 2_000;
const MAX_FOLLOWING: usize = 4_000;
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

/// What holds a mark: a glyph beside it, by its place in the list both stand in, that glyph's place `at` and the mark's
/// own, `by`.
#[derive(Clone, Debug, PartialEq)]
pub struct On {
    pub glyph: usize,
    pub at: Arc<str>,
    pub by: Arc<str>,
}

/// A glyph and how far it is moved from the origin.
#[derive(Clone, Debug, PartialEq)]
pub struct Put {
    pub name: Arc<str>,
    pub dx: f64,
    pub dy: f64,
    pub on: Option<On>,
}

impl Put {
    pub fn new(name: &Arc<str>, dx: f64, dy: f64) -> Put {
        Put { name: Arc::clone(name), dx, dy, on: None }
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

/// The places of a glyph at one weight, in one state of the font.
pub type Spots<'a> = &'a dyn Fn(&str) -> Vec<Spot>;

/// `names`, a letter and its marks in the order they are written, each mark where it sits: on the mark before it if that
/// has the place, else on the letter. `None` when one of them has nowhere to sit.
pub fn compose_by(names: &[Arc<str>], spots: Spots<'_>) -> Option<Vec<Put>> {
    let (first, marks) = names.split_first()?;
    // The places that are free, each with the glyph of `out` that has it.
    let mut free: Vec<(usize, Spot)> = spots(first).into_iter().map(|s| (0, s)).collect();
    let mut out = vec![Put::new(first, 0.0, 0.0)];
    for mark in marks {
        let own = spots(mark);
        let (holder, at, by) = free.iter().find_map(|(i, spot)| partner(&own, &spot.name).map(|by| (*i, spot.clone(), by.clone())))?;
        let (dx, dy) = (at.x - by.x, at.y - by.y);
        let me = out.len();
        // What sits next at this place sits on this mark.
        for next in own.iter().filter(|s| !s.name.starts_with('_')) {
            let moved = Spot { x: next.x + dx, y: next.y + dy, ..next.clone() };
            match free.iter_mut().find(|(_, s)| s.name == next.name) {
                Some(spot) => *spot = (me, moved),
                None => free.push((me, moved)),
            }
        }
        out.push(Put { on: Some(On { glyph: holder, at: at.name, by: by.name }), ..Put::new(mark, dx, dy) });
    }
    Some(out)
}

/// [`partner`] by the names alone: whether a mark with the places `own` sits at `at`.
pub fn partner_named(own: &HashSet<Arc<str>>, at: &str) -> bool {
    let has = |name: &str| own.iter().any(|n| n.strip_prefix('_') == Some(name));
    !at.starts_with('_') && (has(at) || at.rsplit_once('_').is_some_and(|(plain, _)| !plain.is_empty() && has(plain)))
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
    users: HashMap<Arc<str>, Vec<Arc<str>>>,
    /// The same while a line of text shows the same glyphs, each mark held by the same anchors: while every glyph has
    /// places of the same names, wherever they stand, the same parts and the same class.
    pub named: u64,
    /// The script of each mark that goes on the letters of one script only.
    bound: HashMap<Arc<str>, String>,
    /// For each anchor marks sit at, the one to show it by.
    signs: HashMap<Arc<str>, Arc<str>>,
    /// The marks that sit only by the place of a part of another kind, as a dot above right by that of the dot above,
    /// each with the place it should have.
    otherwise: HashMap<Arc<str>, Arc<str>>,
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
        // The maps have no order of their own, so what each glyph gives is added up.
        let named = masters
            .iter()
            .flat_map(|(master, glyphs)| glyphs.iter().map(move |(glyph, anchors)| (master, glyph, anchors)))
            .map(|(master, glyph, anchors)| {
                let mut hash = DefaultHasher::new();
                (master, glyph).hash(&mut hash);
                let all = passed.get(master).is_none_or(|p| p.reach(glyph));
                anchors.iter().filter(|a| all || a.source == AnchorSource::Own).for_each(|a| a.name.hash(&mut hash));
                hash.finish()
            })
            .fold(0u64, u64::wrapping_add);
        let named = font.glyphs.iter().fold(named, |sum, glyph| {
            let mut hash = DefaultHasher::new();
            (&glyph.name, glyph.export, &glyph.info.opentype_category).hash(&mut hash);
            for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
                if let Shape::Component(c) = shape {
                    c.glyph.as_str().hash(&mut hash);
                }
            }
            sum.wrapping_add(hash.finish())
        });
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
        let mut known = Known {
            data,
            order: Rc::clone(&doc.order),
            masters,
            passed,
            marks,
            users,
            named,
            bound: HashMap::new(),
            signs: HashMap::new(),
            otherwise: HashMap::new(),
            font,
        };
        known.bound = known.marks.iter().filter_map(|m| Some((Arc::clone(m), known.belongs(m)?))).collect();
        let mut signs = HashMap::new();
        for mark in known.ranked(&known.marks) {
            for at in known.places(mark).iter().filter_map(|n| n.strip_prefix('_')).filter(|at| !at.is_empty()) {
                signs.entry(Arc::from(at)).or_insert_with(|| Arc::clone(mark));
            }
        }
        known.signs = signs;
        known.otherwise = known.marks.iter().filter_map(|m| Some((Arc::clone(m), known.sits_otherwise(m)?))).collect();
        known
    }

    /// The place `mark` should have, when all it sits by is a place of another kind that a part of it gives.
    fn sits_otherwise(&self, mark: &str) -> Option<Arc<str>> {
        let own = |l: &Layer| l.anchors.iter().any(|a| a.name.starts_with('_'));
        if self.font.glyph(mark)?.layers.iter().any(own) {
            return None;
        }
        let names: Vec<String> = self.places(mark).iter().filter(|n| n.starts_with('_')).map(|n| n.to_string()).collect();
        if names.is_empty() {
            return None;
        }
        attaches_otherwise(&names, &default_anchor_names(&self.font, &self.data, mark)).map(|n| Arc::from(n.as_str()))
    }

    /// Whether `mark` sits only by a place that is not for marks of its kind.
    pub fn is_otherwise(&self, mark: &str) -> bool {
        self.otherwise.contains_key(mark)
    }

    /// Whether any mark has a place to sit by.
    pub fn sits_any(&self) -> bool {
        !self.signs.is_empty()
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

    /// Those of [`Known::places`] that it has in every one of its drawings.
    fn everywhere(&self, glyph: &str) -> HashSet<Arc<str>> {
        let drawn = |m: &&String| self.font.glyph(glyph).is_some_and(|g| g.layer(m).is_some());
        let mut out = self.places(glyph);
        for master in self.masters.keys().filter(drawn) {
            out.retain(|name| self.exported(master, glyph).any(|a| a.name == **name));
        }
        out
    }

    /// The marks that sit at the place `at` of `glyph`, each moved so that its own place lies at the origin. Of a mark
    /// and its form for capitals only the one for this letter is given, and no accent that stands alone.
    pub fn sitting(&self, weight: &Weight, glyph: &str, at: &str) -> Vec<Put> {
        let listed = listed_marks(&self.data, glyph);
        let mark = self.order.entry(glyph).is_some_and(|e| e.kind == Kind::Mark);
        let script = if mark { self.bound(glyph).cloned() } else { self.script(glyph) };
        let goes = |m: &str| script.is_none() || self.bound(m).is_none() || self.bound(m) == script.as_ref();
        let here: Vec<Put> = self
            .marks
            .iter()
            .filter(|m| &***m != glyph && self.typed_after(m) && goes(m) && listed.as_ref().is_none_or(|l| l.iter().any(|n| **n == ***m)))
            .filter_map(|m| partner(&self.exported_spots(weight, m), at).map(|s| Put::new(m, -s.x, -s.y)))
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

    fn exported_spots(&self, weight: &Weight, glyph: &str) -> Vec<Spot> {
        blend(weight, |master| self.exported(master, glyph).cloned().collect())
    }

    /// [`compose_by`] as a line of text is set.
    pub fn compose(&self, weight: &Weight, names: &[Arc<str>]) -> Option<Vec<Put>> {
        compose_by(names, &|glyph| self.exported_spots(weight, glyph))
    }

    /// [`compose_by`] as a letter is built of parts, which have the places of their own parts in any font.
    pub fn assemble(&self, weight: &Weight, names: &[Arc<str>]) -> Option<Vec<Put>> {
        compose_by(names, &|glyph| self.spots(weight, glyph))
    }

    /// The glyphs a glyph is put together from; `None` when it has an outline of its own.
    pub fn parts(&self, glyph: &str) -> Option<Vec<Arc<str>>> {
        let layer = self.font.glyph(glyph)?.layers.first()?;
        let part = |shape: &Shape| match shape {
            Shape::Component(c) => Some(Arc::from(c.glyph.as_str())),
            _ => None,
        };
        layer.shapes.iter().map(part).collect::<Option<Vec<_>>>().filter(|p| p.len() > 1)
    }

    /// The marks a letter is put together with, also inside another part of it: the dots of ب, the accent of á. None for
    /// a mark.
    pub fn marks_within(&self, letter: &str) -> Vec<Arc<str>> {
        let mut out = Vec::new();
        let mut queue: VecDeque<Arc<str>> = VecDeque::from([Arc::from(letter)]);
        for _ in 0..MAX_WITHIN {
            let Some(at) = queue.pop_front() else { break };
            if self.is_mark(&at) {
                if *at != *letter {
                    out.push(at);
                }
                continue;
            }
            queue.extend(self.parts(&at).unwrap_or_default().into_iter().take(MAX_WITHIN));
        }
        out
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
        let has = |e: &&Entry| self.letter(e) && self.masters.keys().any(|m| self.exported(m, &e.name).any(|a| a.name == at));
        let lower = |e: &&Entry| e.kind.plain() != Kind::Upper;
        let entries = || self.order.entries.iter().filter(has);
        let same = || entries().filter(|e| script.is_some() && self.script(&e.name) == script);
        same().find(lower).or_else(|| same().next()).or_else(|| entries().find(lower)).or_else(|| entries().next()).map(|e| Arc::clone(&e.name))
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

    /// Whether the character of `mark` combines with the letter before it; also for a mark without a character.
    pub fn combines(&self, mark: &str) -> bool {
        let code = self.order.entry(mark).and_then(|e| e.code);
        code.is_none_or(|c| matches!(self.data.general_category(c), GeneralCategory::Mn | GeneralCategory::Mc | GeneralCategory::Me))
    }

    /// The mark to show a letter with, out of `marks`: the first that combines with it, else the first one types after a
    /// letter; one with a character before one that only the font's rules give. `None` when all are accents that stand
    /// alone, which have the same anchors but which no letter wears.
    pub fn shown_with<'m>(&self, marks: impl Iterator<Item = &'m Arc<str>>) -> Option<&'m Arc<str>> {
        marks.filter(|m| self.typed_after(m)).min_by_key(|m| self.rank(m))
    }

    fn rank(&self, mark: &str) -> (bool, bool, bool) {
        (!self.combines(mark), !self.stands_on(mark), self.order.entry(mark).is_none_or(|e| e.code.is_none()))
    }

    /// `marks` in the order [`Known::shown_with`] prefers them, without accents that stand alone.
    pub fn ranked<'m>(&self, marks: &'m [Arc<str>]) -> Vec<&'m Arc<str>> {
        let mut marks: Vec<&Arc<str>> = marks.iter().filter(|m| self.typed_after(m)).collect();
        marks.sort_by_cached_key(|m| self.rank(m));
        marks
    }

    /// A mark that sits at the anchor `spot`, or by it: what a name such as `m13` stands for.
    pub fn sign(&self, spot: &str) -> Option<&Arc<str>> {
        let at = spot.strip_prefix('_').unwrap_or(spot);
        self.signs.get(at).or_else(|| self.signs.get(at.rsplit_once('_')?.0))
    }

    /// Why the mark `mark` does not sit on `letter`: the glyph that lacks a place in one of its drawings, and which. `None`
    /// when both have one in all, or when a form of the mark sits there ([`Known::form_for`]). Of several places the letter
    /// could get, it is one the letter has in some drawing, else a usual one for it, else the one most marks sit at.
    pub fn lack(&self, letter: &Arc<str>, mark: &Arc<str>) -> Option<(Arc<str>, Arc<str>)> {
        if let Some(usual) = self.otherwise.get(mark) {
            return Some((Arc::clone(mark), Arc::clone(usual)));
        }
        let mut own: Vec<Arc<str>> = self.places(mark).into_iter().filter(|n| n.len() > 1 && n.starts_with('_')).collect();
        own.sort();
        if own.is_empty() {
            let usual: Option<Arc<str>> =
                default_anchor_names(&self.font, &self.data, mark).iter().find(|n| n.starts_with('_')).map(|n| Arc::from(n.as_str()));
            return Some((Arc::clone(mark), usual.unwrap_or_else(|| "_top".into())));
        }
        let (on, by, some) = (self.everywhere(letter), self.everywhere(mark), self.places(letter));
        let pairs: Vec<(&Arc<str>, &str)> = own.iter().filter_map(|n| Some((n, n.strip_prefix('_')?))).collect();
        if pairs.iter().any(|(own, at)| by.contains(*own) && on.contains(*at)) {
            return None;
        }
        if let Some((own, _)) = pairs.iter().find(|(_, at)| on.contains(*at)) {
            return Some((Arc::clone(mark), (*own).clone()));
        }
        if self.form_for(letter, mark).is_some() {
            return None;
        }
        let usual = default_anchor_names(&self.font, &self.data, letter);
        let sitting = |own: &str| self.marks.iter().filter(|m| self.places(m).contains(own)).count();
        let rank = |(own, at): &&(&Arc<str>, &str)| (some.contains(*at), usual.iter().any(|u| *u == **at), sitting(own));
        let (_, at) = pairs.iter().rev().max_by_key(rank)?;
        Some((Arc::clone(letter), Arc::from(*at)))
    }

    /// The form of `mark` that has a place on `letter`, as `acutecomb.case` on E. Where the mark itself has none, the font
    /// lacks a rule that takes the form instead.
    pub fn form_for(&self, letter: &str, mark: &str) -> Option<Arc<str>> {
        let on = self.everywhere(letter);
        let sits = |m: &str| self.everywhere(m).iter().filter_map(|n| n.strip_prefix('_')).any(|at| on.contains(at));
        self.marks.iter().find(|m| ***m != *mark && stem(m) == stem(mark) && sits(m)).cloned()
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
            let lacks = self.font.masters.iter().any(|m| glyph.layer(&m.id).is_some() && !self.exported(&m.id, &e.name).any(|a| a.name == at));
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
}
