//! Which of its letters `glyph.addMark` gives the mark, decided for all of them together.
//!
//! What counts is the font as it will be stored: with everything that follows from the change ([`crate::followed`]), also in
//! glyphs the command does not name. It is compared with the font as it was, glyph by glyph ([`difference`]), and may differ
//! in nothing that was there but the letters themselves ([`super::mark_giving`]) and what is built with them ([`Decision::follows`]).
//!
//! 1. Anchors. Every letter and mark that needs a first anchor for this gets it, and nothing else. Where that changes a
//!    glyph, those of them that the glyph is built of get none, and the letters that need them are refused with the name of
//!    the glyph. A letter that is to get the mark may change here: it keeps what it has through [`Giving::keep_the_rest`].
//!    One that is refused may not, so it can cost others their anchors in turn ([`Decision::settle`]).
//! 2. Marks. The letters that are left get the mark. One that is not as it should be, or that a glyph is built with which
//!    changes otherwise, is refused; all that fail go at once.
//! 3. When letters were refused in 2, the font is made and compared once more. If something is still otherwise than it
//!    should be, the command fails as a whole.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_components::AnchorCache;
use glyphcraft_components::align::{align_layer_cached, held_by};
use glyphcraft_components::first_places::{lacking_parts, placed_among, with_default_anchors};
use glyphcraft_components::metrics::changed_glyphs;
use glyphcraft_model::{Font, Glyph, Layer, Shape, insert_by_sort_key};

use super::bitmap_region::reference_composites;
use super::glyph_set::fresh_glyph;
use super::holds::{Change, layer_name, lost_hold};
use super::mark_giving::{Giving, ROUNDING, aligning, apart, glyph_of, goes_under_another, placing};
use super::mark_places::{Letter, Look, State};
use crate::{EngineError, Result, work};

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
    let mut made = decision.make()?;
    let (mut verdict, mut result) = decision.judge(&made)?;
    if verdict.fails() {
        decision.refuse(verdict)?;
        made = decision.make()?;
        (verdict, result) = decision.judge(&made)?;
        if let Some(why) = verdict.first() {
            return Err(failed(&why));
        }
    }
    decision.report(made, verdict, &result)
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
        let wanted = |letter: &&'l Letter| {
            work::check()?;
            let refused = goes_under_another(look, letter);
            let needs = if refused.is_some() { Vec::new() } else { lacking_parts(look.font, look.data, &letter.name, &letter.parts) };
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
            for name in changed_glyphs(start, &result) {
                let (Some(was), Some(now)) = (start.glyph(&name), result.glyph(&name)) else { continue };
                let layers: HashSet<String> = differing(was, now).map(|(was, ..)| was.id.clone()).collect();
                if !layers.is_empty() {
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

    /// The font with the mark on every letter that is left. A letter on which it cannot be put is refused, and the font made
    /// again without it.
    fn make(&mut self) -> Result<Made<'l>> {
        let (made, refused) = self.try_to_make()?;
        if refused.is_empty() {
            return Ok(made);
        }
        self.refuse(Verdict { letters: refused, ..Verdict::default() })?;
        let (made, refused) = self.try_to_make()?;
        refused.into_values().next().map_or(Ok(made), |why| Err(failed(&why)))
    }

    fn try_to_make(&self) -> Result<(Made<'l>, BTreeMap<usize, String>)> {
        let (look, start) = (self.look, self.look.font);
        let (mut font, anchored) = with_default_anchors(start, look.data, &self.needed()).map_err(internal)?;
        let on = aligning(&font);
        let (mut givings, mut refused) = (Vec::new(), BTreeMap::new());
        let (mut there, mut new): (Vec<Glyph>, Vec<Glyph>) = (Vec::new(), Vec::new());
        let mut taken: HashSet<u32> = start.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect();
        for (at, wanted) in self.letters.iter().enumerate().filter(|(_, w)| w.refused.is_none()) {
            work::check()?;
            let letter = wanted.letter;
            let was = start.glyph(&letter.name);
            // The parts of a letter that is one itself have their anchors in `font`.
            let old = match font.glyph(&letter.name) {
                Some(glyph) => Glyph::clone(glyph),
                None => {
                    let code: Vec<u32> = letter.code.filter(|c| taken.insert(*c)).into_iter().collect();
                    fresh_glyph(&font, look.data, &letter.name, &code)
                }
            };
            match self.put_on(&font, &on, letter, &old) {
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

    /// `old`, the glyph of `letter`, with the mark on each of its source layers.
    fn put_on(&self, font: &Font, on: &Font, letter: &'l Letter, old: &Glyph) -> std::result::Result<(Giving<'l>, Glyph), String> {
        let mut giving = Giving::new(self.look, font, letter)?;
        let mut glyph = old.clone();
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
        let mut filled: HashMap<&str, HashSet<String>> = HashMap::new();
        for (at, giving) in &made.givings {
            let letter = giving.letter();
            forms.insert(letter.name.clone(), letter.form().to_string());
            places.insert(&letter.name, *at);
            filled.insert(&letter.name, giving.had_nothing());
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
        for name in changed_glyphs(start, &result).into_iter().filter(|name| !forms.contains_key(name)) {
            let (Some(was), Some(now)) = (start.glyph(&name), result.glyph(&name)) else {
                out.other = Some(format!("`{name}` would come or go"));
                continue;
            };
            let with = built_of(&result, &name, &|part| forms.contains_key(part));
            let what = if with.is_empty() {
                differing(was, now).next().map(|(_, layer, d)| (d.what(layer), layer_name(&result, layer)))
            } else {
                let new_in: HashSet<&String> = with.iter().filter_map(|letter| filled.get(letter.as_str())).flatten().collect();
                self.astray(was, now, &new_in).map(|(layer, d)| (d.what(layer), layer_name(&result, layer)))
            };
            let what = what.map(|(what, layer)| format!("{what} of `{name}`, which is built with it, would change ({layer})"));
            let what = match what {
                None if !with.is_empty() => {
                    let lost = lost_hold(&Change::Marks(&forms), start, &result, &name).map_err(internal)?;
                    lost.map(|lost| format!("`{}` in `{name}`, which is built with it, {}", lost.part, lost.told()))
                }
                what => what,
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

    /// The first difference between `was` and `now`, a glyph built with letters that got the mark, that does not follow from
    /// them. What follows is only what alignment does on a layer that stood where alignment has it: a part that stood on an
    /// anchor goes with it. In the masters `new_in`, where one of the letters had nothing, what stands beside it follows its
    /// width, and a part that nobody placed goes on its anchor.
    fn astray<'g>(&self, was: &'g Glyph, now: &'g Glyph, new_in: &HashSet<&String>) -> Option<(&'g Layer, Difference)> {
        let start = self.look.font;
        differing(was, now).find_map(|(old, new, d)| {
            let is_new = new_in.contains(&old.master) || (!old.is_master_layer() && !new_in.is_empty());
            let stood = || match align_layer_cached(start, was, old, &mut AnchorCache::new()) {
                Ok(None) => true,
                Ok(Some(aligned)) => difference(old, &aligned).is_none(),
                Err(_) => false,
            };
            let may_move = || {
                if is_new {
                    return placed_among(start, was, old, &d.parts, &mut AnchorCache::new()).is_empty();
                }
                let held: HashSet<usize> = held_by(start, was, old).unwrap_or_default().iter().map(|h| h.shape).collect();
                d.parts.iter().all(|part| held.contains(part))
            };
            let follows = !d.shapes && (is_new || !(d.width || d.anchors)) && stood() && may_move();
            (!follows).then_some((new, d))
        })
    }

    /// What became of the letters, read from `result`, the font that follows.
    fn report(self, made: Made<'l>, verdict: Verdict, result: &Font) -> Result<Given> {
        let mut out = Given { font: made.font, added: Vec::new(), changed: Vec::new(), waiting: Vec::new(), skipped: Vec::new() };
        let mut waiting: HashMap<usize, String> = verdict.waiting.into_iter().collect();
        for (at, wanted) in self.letters.into_iter().enumerate() {
            let letter = wanted.letter;
            if let Some(why) = wanted.refused {
                out.skipped.push((letter.name.clone(), why));
                continue;
            }
            let has = |glyph: &Glyph| glyph.layers.iter().filter(|l| l.is_source_layer()).all(|l| self.look.state(letter, l) == State::Has);
            if !result.glyph(&letter.name).is_some_and(|g| has(g)) {
                return Err(failed(&format!("`{}` would be without the mark", letter.name)));
            }
            if let Some(what) = waiting.remove(&at) {
                out.waiting.push((letter.name.clone(), what));
            }
            let there = self.look.font.glyph(&letter.name).is_some();
            if there { out.changed.push(letter.name.clone()) } else { out.added.push(letter.name.clone()) }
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
