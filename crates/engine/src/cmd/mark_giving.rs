//! How `glyph.addMark` puts a mark on one letter, and the rule its result is held to.
//!
//! Every mark that is added, or exchanged for another form, ends up on an anchor of what is before it, or as far from its
//! base as in a letter built anew of the same parts ([`compose::composite_glyph`]) where the other letters of the font say
//! so. Else the letter is refused with the reason. This is checked on the finished letter, aligned as the engine aligns it
//! after a command ([`Giving::check`]), not foretold from the parts. Anchors are read with every part where it stands, so
//! that a letter off its aligned place has its mark along with it ([`align::holds_in_place`]).
//!
//! - A mark whose base has nothing drawn yet waits on it, if the base gets the anchor with its first outline: it takes no
//!   room until then. The answer names the letter and what it waits for.
//! - A mark a person placed keeps its place whatever form it is pointed at.
//! - The parts that are there keep their places and the layer its width, on the layers that had the mark already too, whose
//!   parts may have got anchors. Where alignment would change one of them, or move the mark, it is turned off for the parts
//!   of that layer, as in a letter built anew. Marks that stood on another form of the mark follow the new one.
//! - A mark that belongs under one that is there, on the same side, is refused: the other one would have to move.
//! - No component of a glyph built with the letter loses the anchor it stands on ([`super::holds`]).

use std::sync::Arc;

use glyphcraft_components::align::{self, Hold, with_translation};
use glyphcraft_components::default_anchors::default_anchor_names;
use glyphcraft_components::first_places::{placed, said_marks, side_of};
use glyphcraft_components::propagate::upright_anchors;
use glyphcraft_components::{AnchorCache, ComponentIndex, compose, metrics};
use glyphcraft_geom::Point;
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, Shape};

use super::holds::{Change, Lost, layer_name, lost_hold};
use super::mark_places::{Letter, Look, State};

type Told<T> = std::result::Result<T, String>;

/// Two places this close are the same.
const SAME: f64 = 0.01;
/// How far alignment may move a part that is there before that counts: files round.
const ROUNDING: f64 = 1.0;

pub(super) struct Giving<'l> {
    look: &'l Look<'l>,
    letter: &'l Letter,
    /// The font without the change, not even the anchors on the parts.
    before: &'l Font,
    /// Which parts of the letter are marks, and which of those stand where other letters say.
    marks: Vec<bool>,
    said: Vec<bool>,
    /// The letter built anew.
    built: Glyph,
    /// The font with its parts ready and automatic alignment on, to ask where anchors put a mark.
    aligning: Font,
    filled: Vec<Filled>,
}

/// How a mark that no anchor holds may stand.
enum Off {
    /// Where other letters have it.
    AsOthers,
    /// On a base without a drawing, until that has its anchor.
    Waits,
}

/// A layer that got the mark.
struct Filled {
    id: String,
    /// The marks it got: their shape and their part of the letter.
    given: Vec<(usize, usize)>,
    /// The layer as it was, where a form was exchanged and its other shapes are the same.
    was: Option<Layer>,
}

impl<'l> Giving<'l> {
    /// For `letter`, which is in `font` as its parts are ([`glyphcraft_components::first_places::ready_parts`]).
    pub fn new(look: &'l Look<'l>, before: &'l Font, font: &Font, letter: &'l Letter) -> Told<Self> {
        let data = look.data;
        let marks = letter.parts.iter().enumerate().map(|(i, p)| i > 0 && compose::is_mark(font, data, p)).collect();
        let said = said_marks(font, data, &letter.name, &letter.parts);
        let built = compose::composite_glyph(font, data, &letter.name, &letter.parts).map_err(|e| e.to_string())?;
        Ok(Giving { look, letter, before, marks, said, built, aligning: aligning(font), filled: Vec::new() })
    }

    fn part(&self, at: usize) -> &str {
        self.letter.parts.get(at).map_or("", String::as_str)
    }

    fn is_mark(&self, part: usize) -> bool {
        self.marks.get(part).copied().unwrap_or(false)
    }

    /// The part the mark `part` stands on: the last one before it that is no mark.
    fn base_of(&self, part: usize) -> usize {
        (0..part).rev().find(|i| !self.is_mark(*i)).unwrap_or(0)
    }

    /// Gives `layer` of `glyph` the mark where it lacks it, each at its place.
    pub fn fill(&mut self, font: &Font, glyph: &Glyph, layer: &mut Layer) -> Told<()> {
        let Some(composite) = self.built.layer(&layer.master) else { return Ok(()) };
        let state = self.look.state(self.letter, layer);
        let was = layer.clone();
        let given: Vec<(usize, usize)> = match state {
            State::Has | State::Drawn => return Ok(()),
            State::Empty => {
                layer.shapes.clone_from(&composite.shapes);
                if layer.is_master_layer() {
                    layer.width = composite.width;
                }
                (0..layer.shapes.len()).filter(|i| self.is_mark(*i)).map(|i| (i, i)).collect()
            }
            State::Bare => {
                self.insert(font, layer)?;
                let seats = seats(&self.letter.parts, &layer.shapes);
                self.letter.slots.iter().filter_map(|&slot| Some((seats.get(slot).copied().flatten()?, slot))).collect()
            }
            State::Other => self.exchange(glyph, layer),
        };
        for &(shape, part) in &given {
            let built = self.as_built(composite, layer, shape, part);
            let at = match built.filter(|_| self.is_said(layer, part)) {
                Some(at) => Some(at),
                None => holds(&self.aligning, glyph, layer)?.into_iter().find(|h| h.shape == shape).map(|h| h.at).or(built),
            };
            if let Some(at) = at
                && let Some(Shape::Component(c)) = layer.shapes.get_mut(shape)
            {
                c.transform = with_translation(&c.transform, at.x, at.y);
            }
        }
        self.settle(font, glyph, layer, &was, state, &given);
        self.filled.push(Filled { id: layer.id.clone(), given, was: (state == State::Other).then_some(was) });
        Ok(())
    }

    /// Puts the mark among the components of a layer that holds the rest of the letter, after the part it follows.
    fn insert(&self, font: &Font, layer: &mut Layer) -> Told<()> {
        let parts = &self.letter.parts;
        for &slot in &self.letter.slots {
            let mark = self.part(slot);
            let side = side_of(font, self.look.data, mark);
            let over = (slot.saturating_add(1)..parts.len()).take_while(|i| self.is_mark(*i)).filter(|i| !self.letter.slots.contains(i));
            for other in over.map(|i| self.part(i)) {
                let its = side_of(font, self.look.data, other);
                if side.is_none() || its.is_none() || side == its {
                    return Err(format!("`{other}` is on it already and would have to move, since it goes over `{mark}`"));
                }
            }
            let before = seats(parts.get(..slot).unwrap_or_default(), &layer.shapes).last().copied().flatten();
            let at = before.map_or(layer.shapes.len(), |i| i.saturating_add(1)).min(layer.shapes.len());
            layer.shapes.insert(at, Shape::Component(Component::new(mark, 0.0, 0.0)));
        }
        Ok(())
    }

    /// Points the other forms of the mark on `layer`, one of `glyph`, at the form of this letter. Gives those that nobody
    /// placed by hand.
    fn exchange(&self, glyph: &Glyph, layer: &mut Layer) -> Vec<(usize, usize)> {
        let mut slots = self.letter.slots.iter().copied();
        let Some(mut slot) = slots.next() else { return Vec::new() };
        let form = self.part(slot).to_string();
        let mut cache = AnchorCache::new();
        let free: Vec<bool> = (0..layer.shapes.len()).map(|i| !placed(self.before, glyph, layer, i, &mut cache)).collect();
        let mut given = Vec::new();
        for (i, (shape, free)) in layer.shapes.iter_mut().zip(free).enumerate() {
            if let Shape::Component(c) = shape
                && self.look.is_form(&c.glyph)
            {
                c.glyph.clone_from(&form);
                if free {
                    given.push((i, slot));
                }
                slot = slots.next().unwrap_or(slot);
            }
        }
        given
    }

    /// Whether the other letters say where the mark `part` goes on `layer`: they say it for the masters, not for a place
    /// between them.
    fn is_said(&self, layer: &Layer, part: usize) -> bool {
        let between = !layer.is_master_layer() && layer.info.attrs.coordinates.iter().any(Option::is_some);
        !between && self.said.get(part).copied().unwrap_or(false)
    }

    /// Where the mark `part`, the component `shape` of `layer`, is when it stands from its base as in the letter built anew,
    /// `composite`. `None` where the base is not on the layer, or one of the two is turned or scaled there.
    fn as_built(&self, composite: &Layer, layer: &Layer, shape: usize, part: usize) -> Option<Point> {
        let base = self.base_of(part);
        let seat = seats(&self.letter.parts, &layer.shapes).get(base).copied().flatten()?;
        let (from, linear) = placing(composite, base)?;
        let (here, turned) = placing(layer, seat)?;
        let (mark, its) = placing(composite, part)?;
        let (_, given) = placing(layer, shape)?;
        let same = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
        (same(linear, turned) && same(its, given)).then(|| Point::new(here.x + mark.x - from.x, here.y + mark.y - from.y))
    }

    /// Turns alignment off for the parts of `layer`, which was `was`, where it would move a mark in `given` or a part that
    /// was there, or count a mark in the width. A part that stood on an anchor beside another form of the mark may follow.
    fn settle(&self, font: &Font, glyph: &Glyph, layer: &mut Layer, was: &Layer, state: State, given: &[(usize, usize)]) {
        let align = |layer: &Layer| align::align_layer_cached(font, glyph, layer, &mut AnchorCache::new()).ok().flatten();
        let Some(aligned) = align(layer) else { return };
        let follows: Vec<usize> = match state {
            State::Other => align::held_by(self.before, glyph, was).unwrap_or_default().iter().map(|h| h.shape).collect(),
            _ => Vec::new(),
        };
        let changes = |shape: usize| {
            let is_given = given.iter().any(|(given, _)| *given == shape);
            let by = if is_given { SAME } else { ROUNDING };
            (is_given || (state != State::Empty && !follows.contains(&shape))) && moved(layer, &aligned, shape, by)
        };
        // An empty layer has no width of its own to keep.
        let width = align(was).map_or(was.width, |l| l.width);
        if (0..layer.shapes.len()).any(changes) || (state != State::Empty && (aligned.width - width).abs() > SAME) {
            turn_off(layer);
        }
    }

    /// Turns alignment off on the layers of the letter in `font` that were not given the mark and that `result`, `font`
    /// aligned, has otherwise than they were. Whether there is one.
    fn keep_the_rest(&self, font: &mut Font, result: &Font) -> Told<bool> {
        let name = &self.letter.name;
        let (Some(old), Some(new)) = (self.before.glyph(name), result.glyph(name)) else { return Ok(false) };
        let changed = |was: &&Layer| {
            let Some(now) = new.layers.iter().find(|l| l.id == was.id) else { return false };
            (now.width - was.width).abs() > SAME || (0..was.shapes.len()).any(|shape| moved(was, now, shape, SAME))
        };
        let rest = old.layers.iter().filter(|l| l.is_source_layer() && !self.filled.iter().any(|f| f.id == l.id));
        let ids: Vec<&str> = rest.filter(changed).map(|l| l.id.as_str()).collect();
        if ids.is_empty() {
            return Ok(false);
        }
        let mut glyph = font.glyph_mut(name).map_err(|e| e.to_string())?;
        for layer in glyph.layers.iter_mut().filter(|l| ids.contains(&l.id.as_str())) {
            turn_off(layer);
        }
        Ok(true)
    }

    /// Refuses the letter, now in `font` with the mark, where a mark it got does not stand as the module doc says, or
    /// another part lost its hold since `before`. Else says what drawing it waits for, if it does.
    pub fn check(&self, font: &mut Font) -> Told<Option<String>> {
        let (name, before) = (&self.letter.name, self.before);
        let mut result = metrics::realign(before, font.clone()).map_err(|e| e.to_string())?;
        if self.keep_the_rest(font, &result)? {
            result = metrics::realign(before, font.clone()).map_err(|e| e.to_string())?;
        }
        let form = self.letter.slots.first().map_or("", |slot| self.part(*slot));
        let change = Change::Mark { letter: name, form };
        let aligning = aligning(&result);
        let Some(glyph) = result.glyph(name) else { return Err(format!("there is no glyph `{name}`")) };
        let mut waits: Vec<(&str, String)> = Vec::new();
        for filled in &self.filled {
            let Some(layer) = glyph.layers.iter().find(|l| l.id == filled.id) else { continue };
            let mut on = holds(&aligning, glyph, layer)?;
            on.retain(|h| placing(layer, h.shape).is_some_and(|(at, _)| near(at, h.at)));
            for &(shape, part) in &filled.given {
                if on.iter().any(|h| h.shape == shape) {
                    continue;
                }
                match self.off_anchors(&result, layer, shape, part) {
                    Some(Off::AsOthers) => {}
                    Some(Off::Waits) => {
                        let wait = (self.part(self.base_of(part)), layer_name(&result, layer));
                        if !waits.contains(&wait) {
                            waits.push(wait);
                        }
                    }
                    None => return Err(self.why(&result, layer, part)),
                }
            }
            if let (Some(was), Some(old)) = (&filled.was, before.glyph(name)) {
                let held = align::held_by(before, old, was).unwrap_or_default();
                let mut others = held.iter().filter(|h| !filled.given.iter().any(|(given, _)| *given == h.shape));
                if let Some(lost) = others.find_map(|h| Lost::of(&change, name, h, &on, &result, was, layer)) {
                    return Err(format!("`{}` {}", lost.part, lost.told()));
                }
            }
        }
        let waits = waits.first().map(|(base, _)| {
            let layers: Vec<&str> = waits.iter().filter(|(b, _)| b == base).map(|(_, layer)| layer.as_str()).collect();
            format!("it waits for the drawing of `{base}` ({})", layers.join(", "))
        });
        // Most letters are part of nothing, and an index of the font costs more than this look.
        if before.glyph(name).is_none() || user_of(&result, name, name).is_none() {
            return Ok(waits);
        }
        for user in ComponentIndex::new(&result).users(name) {
            if let Some(lost) = lost_hold(&change, before, &result, &user)? {
                return Err(format!("`{}` in `{user}`, which is built with it, {}", lost.part, lost.told()));
            }
        }
        Ok(waits)
    }

    /// How the mark `part`, which no anchor holds, stands as in the letter built anew; `None` where it does not, or where
    /// nothing says that this is on the letter.
    fn off_anchors(&self, font: &Font, layer: &Layer, shape: usize, part: usize) -> Option<Off> {
        let built = self.built.layer(&layer.master).and_then(|composite| self.as_built(composite, layer, shape, part));
        if !placing(layer, shape).zip(built).is_some_and(|((at, _), built)| near(at, built)) {
            return None;
        }
        if self.is_said(layer, part) {
            return Some(Off::AsOthers);
        }
        self.will_hold(font, layer, part).then_some(Off::Waits)
    }

    /// Whether the base of the mark `part` has no drawing yet and gets an anchor for the mark with its first outline: the
    /// default ones, which a layer gets that has none, neither its own nor from its parts
    /// ([`glyphcraft_components::first_places::follow_drawings`]).
    fn will_hold(&self, font: &Font, layer: &Layer, part: usize) -> bool {
        let base = self.part(self.base_of(part));
        if !font.outline(base, &layer.master).is_ok_and(|o| o.elements().is_empty()) || !self.anchors(font, layer, base).is_empty() {
            return false;
        }
        let gets = default_anchor_names(font, self.look.data, base);
        self.targets(font, layer, part).iter().any(|target| gets.contains(target))
    }

    /// The names of the anchors `glyph` has in the master of `layer`, those of its parts among them.
    fn anchors(&self, font: &Font, layer: &Layer, glyph: &str) -> Vec<String> {
        let all = upright_anchors(font, Some(self.look.data), glyph, &layer.master).unwrap_or_default();
        all.into_iter().map(|a| a.name).collect()
    }

    /// The names of the anchors the mark `part` can stand on.
    fn targets(&self, font: &Font, layer: &Layer, part: usize) -> Vec<String> {
        let own = self.anchors(font, layer, self.part(part));
        own.iter().filter_map(|name| name.strip_prefix('_')).filter(|name| !name.is_empty()).map(str::to_string).collect()
    }

    /// Why the mark `part` would stand beside the letter or in a wrong place on it.
    fn why(&self, font: &Font, layer: &Layer, part: usize) -> String {
        let (mark, base, at) = (self.part(part), self.part(self.base_of(part)), layer_name(font, layer));
        let locked = |name: &str| font.glyph(name).is_some_and(|g| g.info.locked);
        if !self.targets(font, layer, part).is_empty() {
            let locked = if locked(base) { " and is locked" } else { "" };
            return format!("`{base}` has no anchor that holds `{mark}`{locked}, and no other letter says where it goes ({at})");
        }
        if locked(mark) {
            return format!("`{mark}` has no anchor of its own and is locked: give it its anchor first");
        }
        match user_of(font, mark, &self.letter.name) {
            Some(user) => format!("`{mark}` has no anchor of its own, and `{user}` uses it: give it its anchor first"),
            None => format!("`{mark}` has no anchor of its own: give it its anchor first"),
        }
    }
}

/// `font` with automatic alignment on.
fn aligning(font: &Font) -> Font {
    let mut out = font.clone();
    if out.info.settings.disables_automatic_alignment == Some(true) {
        Arc::make_mut(&mut out.info).settings.disables_automatic_alignment = None;
    }
    out
}

/// The anchors for the components of `layer`, each where it stands.
fn holds(aligning: &Font, glyph: &Glyph, layer: &Layer) -> Told<Vec<Hold>> {
    align::holds_in_place(aligning, glyph, layer).map_err(|e| e.to_string())
}

/// The first glyph but `not` that has `part` as a component.
fn user_of<'f>(font: &'f Font, part: &str, not: &str) -> Option<&'f str> {
    let has = |glyph: &Glyph| glyph.layers.iter().flat_map(|l| &l.shapes).any(|s| matches!(s, Shape::Component(c) if c.glyph == part));
    font.glyphs.iter().find(|g| g.name != not && has(g)).map(|g| g.name.as_str())
}

/// Turns alignment off for the parts of `layer`.
fn turn_off(layer: &mut Layer) {
    for shape in &mut layer.shapes {
        if let Shape::Component(c) = shape {
            c.info.alignment = Alignment::Disabled;
        }
    }
}

/// Which of `shapes` holds each of `parts`: for each the first component of that glyph that no part before it has.
fn seats(parts: &[String], shapes: &[Shape]) -> Vec<Option<usize>> {
    let mut taken = vec![false; shapes.len()];
    let mut seat = |part: &String| {
        let free = |(i, shape): (usize, &Shape)| {
            let fits = matches!(shape, Shape::Component(c) if c.glyph == *part) && !taken.get(i).copied().unwrap_or(true);
            fits.then_some(i)
        };
        let at = shapes.iter().enumerate().find_map(free)?;
        if let Some(taken) = taken.get_mut(at) {
            *taken = true;
        }
        Some(at)
    };
    parts.iter().map(&mut seat).collect()
}

/// Where the component `shape` of `layer` is, and how it is turned and scaled.
fn placing(layer: &Layer, shape: usize) -> Option<(Point, [f64; 4])> {
    let Some(Shape::Component(c)) = layer.shapes.get(shape) else { return None };
    let [a, b, c, d, x, y] = c.affine().as_coeffs();
    Some((Point::new(x, y), [a, b, c, d]))
}

/// Whether the component `shape` stands more than `by` elsewhere on `now` than on `was`.
fn moved(was: &Layer, now: &Layer, shape: usize, by: f64) -> bool {
    let (Some((a, _)), Some((b, _))) = (placing(was, shape), placing(now, shape)) else { return false };
    (a.x - b.x).abs() > by || (a.y - b.y).abs() > by
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= SAME && (a.y - b.y).abs() <= SAME
}
