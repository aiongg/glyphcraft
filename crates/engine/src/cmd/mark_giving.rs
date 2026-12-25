//! How `glyph.addMark` puts a mark on one letter, and the rule its result is held to.
//!
//! Every mark that is added, or exchanged for another form, ends up on an anchor of what is before it, or as far from its
//! base as in a letter built anew of the same parts ([`compose::composite_glyph`]) where the other letters of the font say
//! so. Else the letter is refused with the reason. This is checked on the finished letter, aligned as the engine aligns it
//! after a command ([`Giving::check`]), not foretold from the parts.
//!
//! - A mark whose base has nothing drawn yet waits on it: it takes no room and follows the anchor the base gets with its
//!   first outline. The answer names the letter and what it waits for.
//! - A mark a person placed keeps its place whatever form it is pointed at.
//! - The parts that are there keep their places and the layer its width. Where alignment would change one of them, or move
//!   the mark, it is turned off for the parts of that layer, as in a letter built anew.
//! - A mark that belongs under one that is there, on the same side, is refused: the other one would have to move.
//! - No component of a glyph built with the letter loses the anchor it stands on ([`super::holds`]).

use std::sync::Arc;

use glyphcraft_components::align::{self, component_alignment, layer_alignment, with_translation};
use glyphcraft_components::first_places::{said_marks, side_of};
use glyphcraft_components::propagate::upright_anchors;
use glyphcraft_components::{AnchorCache, ComponentIndex, compose, metrics};
use glyphcraft_geom::Point;
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, Shape};

use super::holds::{Lost, layer_name, lost_hold};
use super::mark_places::{Letter, Look, State};

type Told<T> = std::result::Result<T, String>;

/// Two places this close are the same.
const SAME: f64 = 0.01;
/// How far alignment may move a part that is there before that counts: files round.
const ROUNDING: f64 = 1.0;

pub(super) struct Giving<'l> {
    look: &'l Look<'l>,
    letter: &'l Letter,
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
    pub fn new(look: &'l Look<'l>, font: &Font, letter: &'l Letter) -> Told<Self> {
        let data = look.data;
        let marks = letter.parts.iter().enumerate().map(|(i, p)| i > 0 && compose::is_mark(font, data, p)).collect();
        let said = said_marks(font, data, &letter.name, &letter.parts);
        let built = compose::composite_glyph(font, data, &letter.name, &letter.parts).map_err(|e| e.to_string())?;
        Ok(Giving { look, letter, marks, said, built, aligning: aligning(font), filled: Vec::new() })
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
            State::Other => self.exchange(font, layer),
        };
        for &(shape, part) in &given {
            let built = self.as_built(composite, layer, part);
            let said = self.said.get(part).copied().unwrap_or(false);
            let on = if said { None } else { on_anchors(&self.aligning, glyph, layer)?.into_iter().find(|a| a.shape == shape).map(|a| a.wanted) };
            if let Some(at) = on.or(built)
                && let Some(Shape::Component(c)) = layer.shapes.get_mut(shape)
            {
                c.transform = with_translation(&c.transform, at.x, at.y);
            }
        }
        settle(font, glyph, layer, &was, state, &given);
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

    /// Points the other forms of the mark on `layer` at the form of this letter. Gives those that alignment places.
    fn exchange(&self, font: &Font, layer: &mut Layer) -> Vec<(usize, usize)> {
        let mut slots = self.letter.slots.iter().copied();
        let Some(mut slot) = slots.next() else { return Vec::new() };
        let form = self.part(slot).to_string();
        let free: Vec<bool> = (0..layer.shapes.len()).map(|i| component_alignment(font, layer, i).is_some()).collect();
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

    /// Where the mark `part` is on `layer` when it stands from its base as in the letter built anew, `composite`. `None`
    /// where the base is not on the layer, or turned or scaled there.
    fn as_built(&self, composite: &Layer, layer: &Layer, part: usize) -> Option<Point> {
        let base = self.base_of(part);
        let seat = seats(&self.letter.parts, &layer.shapes).get(base).copied().flatten()?;
        let (from, linear) = placing(composite, base)?;
        let (here, turned) = placing(layer, seat)?;
        let (mark, _) = placing(composite, part)?;
        let same = linear.iter().zip(turned).all(|(a, b)| (a - b).abs() < 1e-6);
        same.then(|| Point::new(here.x + mark.x - from.x, here.y + mark.y - from.y))
    }

    /// Refuses the letter, now in `font` with the mark, where a mark it got does not stand as the module doc says, or
    /// another part lost its hold since `before`. Else says what drawing it waits for, if it does.
    pub fn check(&self, before: &Font, font: &Font) -> Told<Option<String>> {
        let name = &self.letter.name;
        let result = metrics::realign(before, font.clone()).map_err(|e| e.to_string())?;
        let aligning = aligning(&result);
        let Some(glyph) = result.glyph(name) else { return Err(format!("there is no glyph `{name}`")) };
        let mut waits: Vec<(&str, String)> = Vec::new();
        for filled in &self.filled {
            let Some(layer) = glyph.layers.iter().find(|l| l.id == filled.id) else { continue };
            let on: Vec<usize> = on_anchors(&aligning, glyph, layer)?.into_iter().filter(|a| near(a.stored, a.wanted)).map(|a| a.shape).collect();
            for &(shape, part) in &filled.given {
                if on.contains(&shape) {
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
            let held = match (&filled.was, before.glyph(name)) {
                (Some(was), Some(old)) => align::held_by(before, old, was).unwrap_or_default(),
                _ => Vec::new(),
            };
            let lost = held.iter().find(|(shape, _)| !on.contains(shape) && !filled.given.iter().any(|(given, _)| given == shape));
            if let Some((shape, anchor)) = lost {
                let part = if let Some(Shape::Component(c)) = layer.shapes.get(*shape) { c.glyph.as_str() } else { "a component" };
                return Err(format!("`{part}` would no longer stand on `{anchor}` ({})", layer_name(&result, layer)));
            }
        }
        let waits = waits.first().map(|(base, _)| {
            let layers: Vec<&str> = waits.iter().filter(|(b, _)| b == base).map(|(_, layer)| layer.as_str()).collect();
            format!("it waits for the drawing of `{base}` ({})", layers.join(", "))
        });
        if before.glyph(name).is_none() {
            return Ok(waits);
        }
        for user in ComponentIndex::new(&result).users(name) {
            if let Some(Lost { part, anchor, layer, .. }) = lost_hold(before, &result, &user)? {
                return Err(format!("`{part}` in `{user}`, which is built with it, would no longer stand on `{anchor}` ({layer})"));
            }
        }
        Ok(waits)
    }

    /// How the mark `part`, which no anchor holds, stands as in the letter built anew; `None` where it does not, or where
    /// nothing says that this is on the letter.
    fn off_anchors(&self, font: &Font, layer: &Layer, shape: usize, part: usize) -> Option<Off> {
        let built = self.built.layer(&layer.master).and_then(|composite| self.as_built(composite, layer, part));
        if !placing(layer, shape).zip(built).is_some_and(|((at, _), built)| near(at, built)) {
            return None;
        }
        // The letters say it for the masters, not for a place between them.
        let between = !layer.is_master_layer() && layer.info.attrs.coordinates.iter().any(Option::is_some);
        let said = !between && self.said.get(part).copied().unwrap_or(false);
        if said {
            return Some(Off::AsOthers);
        }
        let undrawn = || font.outline(self.part(self.base_of(part)), &layer.master).is_ok_and(|o| o.elements().is_empty());
        (self.attaches(font, layer, part) && undrawn()).then_some(Off::Waits)
    }

    /// Whether the mark `part` has an anchor to attach by.
    fn attaches(&self, font: &Font, layer: &Layer, part: usize) -> bool {
        let own = upright_anchors(font, Some(self.look.data), self.part(part), &layer.master).unwrap_or_default();
        own.iter().any(|a| a.name.len() > 1 && a.name.starts_with('_'))
    }

    /// Why the mark `part` would stand beside the letter or in a wrong place on it.
    fn why(&self, font: &Font, layer: &Layer, part: usize) -> String {
        let (mark, base, at) = (self.part(part), self.part(self.base_of(part)), layer_name(font, layer));
        let locked = |name: &str| font.glyph(name).is_some_and(|g| g.info.locked);
        if self.attaches(font, layer, part) {
            let locked = if locked(base) { " and is locked" } else { "" };
            return format!("`{base}` has no anchor that holds `{mark}`{locked}, and no other letter says where it goes ({at})");
        }
        if locked(mark) {
            return format!("`{mark}` has no anchor of its own and is locked: give it its anchor first");
        }
        match ComponentIndex::new(font).direct_users(mark).iter().find(|user| **user != self.letter.name) {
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

/// The components of `layer` that anchors hold, with where they are and where the anchors put them.
fn on_anchors(aligning: &Font, glyph: &Glyph, layer: &Layer) -> Told<Vec<align::Attachment>> {
    Ok(layer_alignment(aligning, glyph, layer, &mut AnchorCache::new()).map_err(|e| e.to_string())?.attachments)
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

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= SAME && (a.y - b.y).abs() <= SAME
}

/// Turns alignment off for the parts of `layer`, which was `was`, where it would move a mark in `given` or a part that was
/// there, or count a mark in the width.
fn settle(font: &Font, glyph: &Glyph, layer: &mut Layer, was: &Layer, state: State, given: &[(usize, usize)]) {
    let align = |layer: &Layer| align::align_layer_cached(font, glyph, layer, &mut AnchorCache::new()).ok().flatten();
    let Some(aligned) = align(layer) else { return };
    let moved = |shape: usize, by: f64| {
        let (Some((a, _)), Some((b, _))) = (placing(layer, shape), placing(&aligned, shape)) else { return false };
        (a.x - b.x).abs() > by || (a.y - b.y).abs() > by
    };
    // An empty layer has no width of its own to keep, and one with another form may have marks that follow the new one.
    let width = align(was).map_or(was.width, |l| l.width);
    let changed = given.iter().any(|(shape, _)| moved(*shape, SAME))
        || (state == State::Bare && (0..layer.shapes.len()).any(|shape| moved(shape, ROUNDING)))
        || (state != State::Empty && (aligned.width - width).abs() > SAME);
    if changed {
        for shape in &mut layer.shapes {
            if let Shape::Component(c) = shape {
                c.info.alignment = Alignment::Disabled;
            }
        }
    }
}
