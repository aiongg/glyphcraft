//! Which of its letters `glyph.addMark` gives the mark, decided for all of them together.
//!
//! What counts is the font as it will be stored: with everything that follows from the change ([`crate::followed`]), also in
//! glyphs the command does not name. It is compared with the font as it was, glyph by glyph ([`difference`]), and may differ
//! in nothing that was there but the letters themselves ([`super::mark_giving`]) and what is built with them
//! ([`Decision::astray`]). A part that loses the anchor it stands on may stay where it is, so the anchors are compared too, in
//! every glyph that uses a changed one, at any depth ([`reached`]). One thing is not judged: the width of a color layer, which
//! follows its master layer when the command is stored.
//!
//! 1. Anchors. Every letter and mark that needs a first anchor for this gets it, and nothing else. Where that changes a
//!    glyph, those of them that the glyph is built of get none, and the letters that need them are refused with the name of
//!    the glyph. A letter that is to get the mark may change here: it keeps what it has through [`Giving::keep_the_rest`].
//!    One that is refused may not, so it can cost others their anchors in turn ([`Decision::settle`]).
//! 2. Marks. The letters that are left get the mark. One that is not as it should be, or that a glyph is built with which
//!    changes otherwise, is refused.
//! 3. The font is made and compared again without the refused ones, until it is as it should be: a glyph may be built with
//!    other letters in each master, and what stood on a letter that is refused may go on one that is left. When that takes
//!    more than [`ROUNDS`], the command fails as a whole.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use glyphcraft_components::align::{Before, Hold, Step, align_layer_after, held_by};
use glyphcraft_components::first_places::{Pairs, lacking_parts, placed_among, with_default_anchors};
use glyphcraft_components::metrics::changed_glyphs;
use glyphcraft_components::propagate::{BaseRead, base_read};
use glyphcraft_components::{AnchorCache, ComponentIndex};
use glyphcraft_model::{Component, Font, Glyph, Layer, Shape, insert_by_sort_key};

use super::bitmap_region::reference_composites;
use super::glyph_set::fresh_glyph;
use super::holds::{Change, layer_name, lost_hold};
use super::mark_giving::{Giving, ROUNDING, aligning, apart, glyph_of, goes_under_another, placing};
use super::mark_places::{Letter, Look, State};
use crate::base_groups::{MasterMetrics, blank, groups_of};
use crate::{EngineError, Result, work};

/// How many times the font is made and compared for one command, at most. Each time but the last refuses a letter.
const ROUNDS: usize = 32;

/// What became of the letters, in the order they were named.
pub(super) struct Given {
    /// The font with the marks; what follows from them is left to the session.
    pub font: Font,
    pub added: Vec<String>,
    pub changed: Vec<String>,
    /// The letters among those whose mark waits, and for what.
    pub waiting: Vec<(String, String)>,
    pub skipped: Vec<(String, String)>,
}

/// Gives the mark of `look` to those of `letters` that can have it. None of them is locked, and each lacks the mark or has
/// another form of it.
pub(super) fn give(look: &Look, letters: &[&Letter]) -> Result<Given> {
    let mut decision = Decision::new(look, letters)?;
    decision.give_anchors()?;
    let mut why = String::new();
    for _ in 0..ROUNDS {
        let (made, cannot) = decision.make()?;
        let verdict = if cannot.is_empty() {
            let (verdict, result) = decision.judge(&made)?;
            if !verdict.fails() {
                return decision.report(made, verdict, &result);
            }
            verdict
        } else {
            Verdict { letters: cannot, ..Verdict::default() }
        };
        why = verdict.first().unwrap_or_default();
        decision.refuse(verdict)?;
    }
    Err(failed(&why))
}

fn failed(why: &str) -> EngineError {
    EngineError::Disabled("glyph.addMark".to_string(), format!("nothing was changed, since {why}"))
}

fn internal(e: impl std::fmt::Display) -> EngineError {
    failed(&e.to_string())
}

struct Wanted<'l> {
    letter: &'l Letter,
    /// The parts that get their first anchors for it.
    needs: Vec<String>,
    refused: Option<String>,
}

/// What the first anchors change in a glyph as it was.
struct Moved {
    /// The ids of the layers.
    layers: HashSet<String>,
    /// Those of the parts that get anchors which the glyph is built of, or is.
    of: Vec<String>,
}

struct Decision<'l> {
    look: &'l Look<'l>,
    letters: Vec<Wanted<'l>>,
    /// The parts that may not get anchors, each with the glyph that would change.
    barred: BTreeMap<String, String>,
    moved: HashMap<String, Moved>,
}

/// The font with the marks.
struct Made<'l> {
    font: Font,
    /// The parts that got anchors.
    anchored: Vec<String>,
    /// The letters that got the mark, by their place in [`Decision::letters`].
    givings: Vec<(usize, Giving<'l>)>,
}

/// What is not as it should be in the font that follows.
#[derive(Default)]
struct Verdict {
    letters: BTreeMap<usize, String>,
    /// Parts whose anchors changed a glyph.
    parts: BTreeMap<String, String>,
    /// A glyph that changed for no reason that is known here.
    other: Option<String>,
    waiting: Vec<(usize, String)>,
}

impl Verdict {
    fn fails(&self) -> bool {
        self.first().is_some()
    }

    fn first(&self) -> Option<String> {
        let part = || self.parts.iter().next().map(|(part, glyph)| format!("an anchor on `{part}` would change `{glyph}`"));
        self.letters.values().next().cloned().or_else(part).or_else(|| self.other.clone())
    }
}

impl<'l> Decision<'l> {
    fn new(look: &'l Look<'l>, letters: &[&'l Letter]) -> Result<Self> {
        let pairs = Pairs::of(look.font);
        let wanted = |letter: &&'l Letter| {
            work::check()?;
            let refused = goes_under_another(look, letter);
            let needs = if refused.is_some() { Vec::new() } else { lacking_parts(&pairs, look.data, &letter.name, &letter.parts) };
            Ok(Wanted { letter, needs, refused })
        };
        let letters = letters.iter().map(wanted).collect::<Result<_>>()?;
        Ok(Decision { look, letters, barred: BTreeMap::new(), moved: HashMap::new() })
    }

    /// The parts the letters that are left need anchors on, each once.
    fn needed(&self) -> Vec<String> {
        let mut seen: HashSet<&str> = HashSet::new();
        let all = self.letters.iter().filter(|w| w.refused.is_none()).flat_map(|w| &w.needs);
        all.filter(|part| seen.insert(part.as_str())).cloned().collect()
    }

    /// Step 1: finds what the first anchors change, and settles who gets some.
    fn give_anchors(&mut self) -> Result<()> {
        let start = self.look.font;
        let (font, given) = with_default_anchors(start, self.look.data, &self.needed()).map_err(internal)?;
        // A locked part, or one without a drawing, gets none, and the letter is judged without.
        for wanted in &mut self.letters {
            wanted.needs.retain(|part| given.contains(part));
        }
        if !given.is_empty() {
            let result = crate::followed(start, &font, self.look.data).map_err(internal)?;
            let no_marks = HashMap::new();
            for name in reached(start, &result) {
                work::check()?;
                let (Some(was), Some(now)) = (start.glyph(&name), result.glyph(&name)) else { continue };
                let layers: HashSet<String> = differing(was, now).map(|(was, ..)| was.id.clone()).collect();
                if !layers.is_empty() || lost_hold(&Change::Marks(&no_marks), start, &result, self.look.data, &name).map_err(internal)?.is_some() {
                    let of = built_of(start, &name, &|part| given.iter().any(|g| g == part));
                    self.moved.insert(name, Moved { layers, of });
                }
            }
            let named: HashSet<&str> = self.letters.iter().map(|w| w.letter.name.as_str()).collect();
            let mut others: Vec<(&String, &Moved)> = self.moved.iter().filter(|(name, _)| !named.contains(name.as_str())).collect();
            others.sort_by_key(|(name, _)| *name);
            for (name, moved) in others {
                for part in &moved.of {
                    self.barred.entry(part.clone()).or_insert_with(|| name.clone());
                }
            }
        }
        self.settle();
        Ok(())
    }

    /// Refuses the letters that need a part which may not get anchors, and bars the parts whose anchors would change a letter
    /// that is refused, until neither finds another one. Both follow from what is built of what: no font is made for it.
    fn settle(&mut self) {
        loop {
            let mut more = false;
            for wanted in &mut self.letters {
                if wanted.refused.is_none()
                    && let Some((part, glyph)) = wanted.needs.iter().find_map(|part| self.barred.get_key_value(part))
                {
                    let lacks = if wanted.letter.is_the_mark(part) { "of its own" } else { "for the mark" };
                    let who = if part == glyph { "it".to_string() } else { format!("`{glyph}`, which uses it") };
                    wanted.refused = Some(format!("`{part}` has no anchor {lacks}, and one would change {who}: give it its anchor first"));
                    more = true;
                }
                if wanted.refused.is_some()
                    && let Some(moved) = self.moved.remove(&wanted.letter.name)
                {
                    for part in moved.of {
                        self.barred.entry(part).or_insert_with(|| wanted.letter.name.clone());
                    }
                    more = true;
                }
            }
            if !more {
                return;
            }
        }
    }

    fn refuse(&mut self, verdict: Verdict) -> Result<()> {
        if let Some(why) = verdict.other {
            return Err(failed(&why));
        }
        for (at, why) in verdict.letters {
            if let Some(wanted) = self.letters.get_mut(at) {
                wanted.refused = Some(why);
            }
        }
        for (part, glyph) in verdict.parts {
            self.barred.entry(part).or_insert(glyph);
        }
        self.settle();
        Ok(())
    }

    /// The font with the mark on every letter that is left, and the letters on which it cannot be put.
    fn make(&self) -> Result<(Made<'l>, BTreeMap<usize, String>)> {
        let (look, start) = (self.look, self.look.font);
        let (mut font, anchored) = with_default_anchors(start, look.data, &self.needed()).map_err(internal)?;
        let (on, pairs) = (aligning(&font), Pairs::of(&font));
        let (mut givings, mut refused) = (Vec::new(), BTreeMap::new());
        let (mut there, mut new): (Vec<Glyph>, Vec<Glyph>) = (Vec::new(), Vec::new());
        let mut taken: HashSet<u32> = start.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect();
        for (at, wanted) in self.letters.iter().enumerate().filter(|(_, w)| w.refused.is_none()) {
            work::check()?;
            let letter = wanted.letter;
            let was = start.glyph(&letter.name);
            // The parts of a letter that is one itself have their anchors in `font`.
            let old = match font.glyph(&letter.name) {
                Some(glyph) => with_layers_for(glyph, look.masters_of(letter)),
                None => {
                    let code: Vec<u32> = letter.code.filter(|c| taken.insert(*c)).into_iter().collect();
                    fresh_glyph(&font, look.data, &letter.name, &code)
                }
            };
            match self.put_on(&font, &pairs, &on, letter, &old) {
                Ok((giving, glyph)) => {
                    givings.push((at, giving));
                    if was.is_some() { there.push(glyph) } else { new.push(glyph) }
                }
                Err(why) => {
                    refused.insert(at, why);
                }
            }
        }
        for glyph in there {
            let name = glyph.name.clone();
            *font.glyph_mut(&name)? = glyph;
        }
        let added: Vec<String> = new.iter().map(|g| g.name.clone()).collect();
        insert_by_sort_key(&mut font, look.data, new)?;
        reference_composites(&mut font, &added);
        Ok((Made { font, anchored, givings }, refused))
    }

    /// `old`, the glyph of `letter`, with the mark on each of its source layers. `pairs` are those of `font`.
    fn put_on(&self, font: &Font, pairs: &Pairs, on: &Font, letter: &'l Letter, old: &Glyph) -> std::result::Result<(Giving<'l>, Glyph), String> {
        let mut giving = Giving::new(self.look, font, pairs, letter)?;
        let mut glyph = old.clone();
        if !glyph.layers.iter().any(Layer::is_source_layer) {
            return Err("there is no master for which each of its parts has a layer".to_string());
        }
        for layer in glyph.layers.iter_mut().filter(|l| l.is_source_layer()) {
            giving.fill(font, on, old, layer)?;
        }
        if let Some(moved) = self.moved.get(&letter.name) {
            giving.keep_the_rest(&mut glyph, &moved.layers);
        }
        Ok((giving, glyph))
    }

    /// Compares what follows from `made` with the font as it was. Gives that font too.
    fn judge(&self, made: &Made<'l>) -> Result<(Verdict, Font)> {
        let start = self.look.font;
        let result = crate::followed(start, &made.font, self.look.data).map_err(internal)?;
        let on = aligning(&result);
        let mut out = Verdict::default();
        let mut forms: HashMap<String, String> = HashMap::new();
        let mut places: HashMap<&str, usize> = HashMap::new();
        let mut empty: Empty = HashMap::new();
        for (at, giving) in &made.givings {
            let letter = giving.letter();
            forms.insert(letter.name.clone(), letter.form().to_string());
            places.insert(&letter.name, *at);
            empty.insert(&letter.name, giving.had_nothing());
        }
        for (at, giving) in &made.givings {
            work::check()?;
            match giving.check(&result, &on, &forms) {
                Ok(None) => {}
                Ok(Some(what)) => out.waiting.push((*at, what)),
                Err(why) => {
                    out.letters.insert(*at, why);
                }
            }
        }
        for name in reached(start, &result).into_iter().filter(|name| !forms.contains_key(name)) {
            work::check()?;
            let (Some(was), Some(now)) = (start.glyph(&name), result.glyph(&name)) else {
                out.other = Some(format!("`{name}` would come or go"));
                continue;
            };
            let mut with = built_of(&result, &name, &|part| forms.contains_key(part));
            let changed =
                if with.is_empty() { differing(was, now).next().map(|(_, new, d)| (new, d)) } else { self.astray(&result, was, now, &empty)? };
            let what = match changed {
                Some((layer, d)) => {
                    // The letters on that layer are the cause, when there are some.
                    let there = letters_on(&result, layer, &forms);
                    if !there.is_empty() {
                        with = there;
                    }
                    Some(format!("{} of `{name}`, which is built with it, would change ({})", d.what(layer), layer_name(&result, layer)))
                }
                None => {
                    let lost = lost_hold(&Change::Marks(&forms), start, &result, self.look.data, &name).map_err(internal)?;
                    lost.map(|lost| format!("`{}` in `{name}`, which is built with it, {}", lost.part, lost.told()))
                }
            };
            let Some(what) = what else { continue };
            for letter in &with {
                if let Some(at) = places.get(letter.as_str()) {
                    out.letters.entry(*at).or_insert_with(|| what.clone());
                }
            }
            if with.is_empty() {
                let of = built_of(start, &name, &|part| made.anchored.iter().any(|a| a == part));
                if of.is_empty() {
                    out.other = Some(format!("`{name}` would change"));
                }
                for part in of {
                    out.parts.entry(part).or_insert_with(|| name.clone());
                }
            }
        }
        Ok((out, result))
    }

    /// The first difference between `was` and `now`, a glyph of `result` built with letters that got the mark, that does not
    /// follow from them. What follows is only what alignment does on a layer that stood where alignment has it: a part that
    /// stood on an anchor goes with it. On a layer that draws with a letter that was empty there (`empty`), what stands beside
    /// that letter follows its width, and a part that nobody placed goes on an anchor of that letter, and of no other one.
    fn astray<'g>(&self, result: &Font, was: &'g Glyph, now: &'g Glyph, empty: &Empty) -> Result<Option<(&'g Layer, Difference)>> {
        let start = self.look.font;
        for (old, new, d) in differing(was, now) {
            let is_new = draws_with_empty(result, new, empty);
            let stood = || match align_layer_after(&mut Before::new(start), start, was, old, &mut AnchorCache::new(self.look.data)) {
                Ok(None) => true,
                Ok(Some(aligned)) => difference(old, &aligned).is_none(),
                Err(_) => false,
            };
            if d.shapes || !stood() {
                return Ok(Some((new, d)));
            }
            let held: HashSet<usize> = held_by(start, self.look.data, was, old).unwrap_or_default().iter().map(|h| h.shape).collect();
            let mut parts: Vec<usize> = d.parts.iter().copied().filter(|part| !held.contains(part)).collect();
            if is_new && !parts.is_empty() {
                let holds = held_by(result, self.look.data, now, new).map_err(internal)?;
                let by_hand = placed_among(start, was, old, &parts, &mut AnchorCache::new(self.look.data));
                let on_another = |part: &usize| holds.iter().any(|h| h.shape == *part && !comes_from_empty(result, new, h, empty));
                parts.retain(|part| by_hand.contains(part) || on_another(part));
            }
            if !parts.is_empty() || !is_new && (d.width || d.anchors) {
                return Ok(Some((new, Difference { parts, ..d })));
            }
        }
        Ok(None)
    }

    /// What became of the letters, read from `result`, the font that follows.
    fn report(self, made: Made<'l>, verdict: Verdict, result: &Font) -> Result<Given> {
        let mut out = Given { font: made.font, added: Vec::new(), changed: Vec::new(), waiting: Vec::new(), skipped: Vec::new() };
        let mut waiting: HashMap<usize, String> = verdict.waiting.into_iter().collect();
        let mut metrics = MasterMetrics::new();
        for (at, wanted) in self.letters.into_iter().enumerate() {
            work::check()?;
            let letter = wanted.letter;
            if let Some(why) = wanted.refused {
                out.skipped.push((letter.name.clone(), why));
                continue;
            }
            let has = |glyph: &Glyph| {
                self.look.masters_of(letter).all(|master| glyph.layer(master).is_some())
                    && glyph.layers.iter().any(Layer::is_source_layer)
                    && glyph.layers.iter().filter(|l| l.is_source_layer()).all(|l| self.look.state(letter, l) == State::Has)
            };
            if !result.glyph(&letter.name).is_some_and(|g| has(g)) {
                return Err(failed(&format!("`{}` would be without the mark", letter.name)));
            }
            if let Some(what) = waiting.remove(&at) {
                out.waiting.push((letter.name.clone(), what));
            }
            let was = self.look.font.glyph(&letter.name);
            if was.is_none_or(|g| blank(g))
                && let Some(drawn) = result.glyph(&letter.name)
            {
                out.font.glyph_mut(&letter.name)?.kern_groups = groups_of(result, self.look.data, drawn, &mut metrics);
            }
            let list = if was.is_some() { &mut out.changed } else { &mut out.added };
            list.push(letter.name.clone());
        }
        Ok(out)
    }
}

/// How a layer is otherwise than it was, beyond what files round.
#[derive(Default)]
struct Difference {
    /// It has other shapes, or a path or the scale or turn of a component is another one.
    shapes: bool,
    /// The components that stand elsewhere, as indexes into its shapes.
    parts: Vec<usize>,
    width: bool,
    /// An anchor that was there is gone or elsewhere.
    anchors: bool,
}

impl Difference {
    /// What to call it, on `layer`.
    fn what(&self, layer: &Layer) -> String {
        match self.parts.first() {
            _ if self.shapes => "the drawing".to_string(),
            Some(part) => format!("the place of `{}`", glyph_of(layer, *part)),
            None if self.width => "the width".to_string(),
            None => "an anchor".to_string(),
        }
    }
}

/// How `now` differs from `was`; `None` where everything that was there is as it was. New anchors are no difference, and a
/// layer that held nothing has nothing to lose.
fn difference(was: &Layer, now: &Layer) -> Option<Difference> {
    if was.shapes.is_empty() && !now.shapes.is_empty() {
        return None;
    }
    let mut out = Difference { width: (was.width - now.width).abs() > ROUNDING, ..Difference::default() };
    out.shapes = was.shapes.len() != now.shapes.len();
    for (at, (a, b)) in was.shapes.iter().zip(&now.shapes).enumerate() {
        match (a, b) {
            (Shape::Component(a), Shape::Component(b)) => {
                let (Some((from, turned)), Some((to, turns))) = (placing(was, at), placing(now, at)) else { continue };
                out.shapes |= a.glyph != b.glyph || turned != turns;
                if apart(from, to, ROUNDING) {
                    out.parts.push(at);
                }
            }
            _ => out.shapes |= a != b,
        }
    }
    // Most anchors are where they were in the list too.
    let stays = |(at, a): (usize, &glyphcraft_model::Anchor)| {
        let same = |b: &glyphcraft_model::Anchor| a.name == b.name && (a.x - b.x).abs() <= ROUNDING && (a.y - b.y).abs() <= ROUNDING;
        now.anchors.get(at).is_some_and(same) || now.anchors.iter().any(same)
    };
    out.anchors = !was.anchors.iter().enumerate().all(stays);
    (out.shapes || out.width || out.anchors || !out.parts.is_empty()).then_some(out)
}

/// The layers of `was` that are otherwise in `now`: as they were, as they are, and how they differ. One that is gone differs
/// from an empty one.
fn differing<'g>(was: &'g Glyph, now: &'g Glyph) -> impl Iterator<Item = (&'g Layer, &'g Layer, Difference)> {
    was.layers.iter().filter_map(|old| match now.layers.iter().find(|l| l.id == old.id) {
        Some(new) => difference(old, new).map(|d| (old, new, d)),
        None => Some((old, old, Difference { shapes: true, ..Difference::default() })),
    })
}

/// The glyphs that are otherwise in `now` than in `was`, then those that use one of them, directly or through others.
fn reached(was: &Font, now: &Font) -> Vec<String> {
    let mut out = changed_glyphs(was, now);
    if !out.is_empty() {
        let users = ComponentIndex::new(now).dependents(out.iter().map(String::as_str));
        let seen: HashSet<String> = out.iter().cloned().collect();
        out.extend(users.into_iter().filter(|name| !seen.contains(name)));
    }
    out
}

/// `glyph` with a layer for each of `masters` that it has none for: it holds nothing there.
fn with_layers_for<'a>(glyph: &Glyph, masters: impl Iterator<Item = &'a str>) -> Glyph {
    let mut out = glyph.clone();
    for master in masters {
        if out.layer(master).is_none() {
            out.layers.push(Layer::new(master, 0.0));
        }
    }
    out
}

/// The letters that got the mark, each with the ids of its layers that held nothing before.
type Empty<'l> = HashMap<&'l str, HashSet<String>>;

/// The layers of its glyph that the component `c` on `layer` is drawn from: one, or for a place between the masters at
/// which the glyph has no layer every source of it.
fn read_by<'f>(font: &'f Font, layer: &Layer, c: &Component) -> Vec<&'f Layer> {
    let Some(glyph) = font.glyph(&c.glyph) else { return Vec::new() };
    match base_read(font, glyph, layer, c) {
        Some(BaseRead::Layer(read)) => vec![read],
        Some(BaseRead::Located { .. }) => glyph.layers.iter().filter(|l| l.is_source_layer()).collect(),
        None => Vec::new(),
    }
}

/// Calls `visit` with each component that `layer` is drawn with, at any depth, and the layers it is drawn from, until it
/// gives true; whether it did.
fn any_drawn(font: &Font, layer: &Layer, visit: &mut dyn FnMut(&Component, &[&Layer]) -> bool) -> bool {
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    let mut next: Vec<&Layer> = vec![layer];
    while let Some(layer) = next.pop() {
        for shape in &layer.shapes {
            let Shape::Component(c) = shape else { continue };
            let read = read_by(font, layer, c);
            if visit(c, &read) {
                return true;
            }
            // By the name the font has, which lives as long as the font.
            let Some(glyph) = font.glyph(&c.glyph) else { continue };
            next.extend(read.into_iter().filter(|l| seen.insert((glyph.name.as_str(), l.id.as_str()))));
        }
    }
    false
}

/// Whether `layer` is drawn with a layer of a letter that held nothing before.
fn draws_with_empty(font: &Font, layer: &Layer, empty: &Empty) -> bool {
    any_drawn(font, layer, &mut |c, read| is_empty_there(empty, c, read))
}

fn is_empty_there(empty: &Empty, c: &Component, read: &[&Layer]) -> bool {
    empty.get(c.glyph.as_str()).is_some_and(|ids| read.iter().any(|l| ids.contains(&l.id)))
}

/// The letters among `forms` that `layer` is drawn with, sorted.
fn letters_on(font: &Font, layer: &Layer, forms: &HashMap<String, String>) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    any_drawn(font, layer, &mut |c, _| {
        if forms.contains_key(&c.glyph) {
            out.insert(c.glyph.clone());
        }
        false
    });
    out.into_iter().collect()
}

/// Whether the anchor of `hold`, on `layer`, is offered by a letter that held nothing where `layer` is drawn from it.
fn comes_from_empty(font: &Font, layer: &Layer, hold: &Hold, empty: &Empty) -> bool {
    let mut layers: Vec<&Layer> = vec![layer];
    for step in &hold.by {
        layers = read_at(font, &layers, step);
        if empty.get(step.glyph.as_str()).is_some_and(|ids| layers.iter().any(|l| ids.contains(&l.id))) {
            return true;
        }
    }
    false
}

/// The layers of the glyph of `step` that `layers`, those of one glyph, draw it from. Each once: several layers may draw it
/// from all of its layers, and so on at every depth.
fn read_at<'f>(font: &'f Font, layers: &[&Layer], step: &Step) -> Vec<&'f Layer> {
    let mut seen: HashSet<&'f str> = HashSet::new();
    let mut out: Vec<&'f Layer> = Vec::new();
    for layer in layers {
        if let Some(Shape::Component(c)) = layer.shapes.get(step.shape)
            && c.glyph == step.glyph
        {
            out.extend(read_by(font, layer, c).into_iter().filter(|read| seen.insert(read.id.as_str())));
        }
    }
    out
}

/// The glyphs that `wanted` picks among `name` itself and what it is built of, on any layer and however deep, sorted.
fn built_of(font: &Font, name: &str, wanted: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::from([name]);
    let mut next: Vec<&str> = vec![name];
    let mut out: Vec<String> = Vec::new();
    while let Some(at) = next.pop() {
        if wanted(at) {
            out.push(at.to_string());
        }
        let Some(glyph) = font.glyph(at) else { continue };
        for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
            if let Shape::Component(c) = shape
                && seen.insert(c.glyph.as_str())
            {
                next.push(&c.glyph);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_model::Axis;

    use super::*;

    /// Every layer of a glyph draws the next one from all layers of that, none of which is at its place. The way down holds the
    /// layers of one glyph at a time, however deep it goes, and still finds the letter at the end.
    #[test]
    fn the_way_to_an_anchor_does_not_grow_with_the_depth() {
        const DEPTH: usize = 30;
        let mut font = Font::new("Test");
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let master = font.masters[0].id.clone();
        let layers = |at: usize| -> Vec<Layer> {
            let part = Shape::Component(Component::new(format!("q{}", at + 1), 0.0, 0.0));
            let between = (0..3).map(|k| {
                let mut layer = Layer::new(master.as_str(), 500.0);
                layer.id = format!("q{at}.{k}");
                layer.info.attrs.coordinates = glyphcraft_model::PerAxis::as_read(vec![Some((1000 + 10 * at + k) as f64)]);
                layer
            });
            let mut out: Vec<Layer> = std::iter::once(Layer::new(master.as_str(), 500.0)).chain(between).collect();
            out.iter_mut().for_each(|l| l.shapes = vec![part.clone()]);
            out
        };
        for at in 1..=DEPTH {
            let mut glyph = Glyph::new(format!("q{at}"));
            glyph.layers = layers(at);
            font.glyphs.push(glyph);
        }
        let top = layers(0);
        let by: Vec<Step> = (1..=DEPTH).map(|at| Step { shape: 0, glyph: format!("q{at}") }).collect();
        let mut on: Vec<&Layer> = vec![&top[1]];
        for step in &by {
            on = read_at(&font, &on, step);
            assert_eq!(on.len(), 4, "{}", step.glyph);
        }
        let hold = Hold { shape: 1, anchor: "top".to_string(), by, at: glyphcraft_geom::Point::ZERO };
        let last = format!("q{DEPTH}");
        for (id, comes) in [(format!("{last}.2"), true), ("another".to_string(), false)] {
            let empty: Empty = HashMap::from([(last.as_str(), HashSet::from([id]))]);
            assert_eq!(comes_from_empty(&font, &top[1], &hold, &empty), comes);
        }
    }
}
