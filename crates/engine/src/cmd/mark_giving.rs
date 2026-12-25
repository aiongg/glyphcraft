//! How `glyph.addMark` puts a mark on one letter, and the rule its result is held to.
//!
//! [`Giving::fill`] puts the mark on a copy of the letter. [`Giving::check`] judges the letter in the font as it will be
//! stored, against the one that was there, on every layer; what happens to the other glyphs, and to a letter that is
//! refused, is decided for the whole command ([`super::mark_decision`]). It is refused with the reason unless
//! - its layers hold the parts they were given. An automatic layer is built anew from its recipe, which may have others;
//! - every mark that was added, or exchanged for another form, stands on an anchor of what is before it, or as far from its
//!   base as in a letter built anew of the same parts ([`compose::composite_glyph`]) where the other letters of the font say
//!   so. A mark whose base has nothing drawn yet may wait instead, if the base gets the anchor with its first outline and
//!   alignment then moves the mark; the answer names the letter and what it waits for;
//! - the parts that stood on another form of the mark stand on the new one, and on a layer that was not given the mark every
//!   part finds the anchor it stood on;
//! - every other part and the width are where they were, on the layers that had the mark already too, whose parts may have
//!   got anchors. A form a person placed is such a part: it is exchanged in its place.
//!
//! To get there, anchors are read with every part where it stands ([`align::holds_in_place`]), so that a letter off its
//! aligned place has its mark along with it, and alignment is turned off for the parts of a layer where it would change what
//! has to stay, as in a letter built anew. A mark that belongs under one that is there, on the same side, is refused: the
//! other one would have to move.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::align::{self, Hold, component_alignment, with_translation};
use glyphcraft_components::auto_layer::layer_recipe;
use glyphcraft_components::default_anchors::default_anchor_names;
use glyphcraft_components::first_places::{Pairs, placed_for_any_drawing, said_marks, side_of};
use glyphcraft_components::propagate::upright_anchors;
use glyphcraft_components::{AnchorCache, compose};
use glyphcraft_geom::Point;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, Shape};

use super::holds::{Change, Lost, layer_name};
use super::mark_places::{Letter, Look, State};

type Told<T> = std::result::Result<T, String>;

/// Two places this close are the same.
const SAME: f64 = 0.01;
/// How far a part or the width may be from where alignment has it before that counts: files round.
pub(super) const ROUNDING: f64 = 1.0;
/// Most components on a layer whose mark is exchanged: more are no letter with its marks.
const MAX_EXCHANGED: usize = 256;

pub(super) struct Giving<'l> {
    look: &'l Look<'l>,
    letter: &'l Letter,
    /// Which parts of the letter are marks, and which of those stand where other letters say.
    marks: Vec<bool>,
    said: Vec<bool>,
    /// The letter built anew.
    built: Glyph,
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
    /// The glyphs of its shapes, in order.
    parts: Vec<String>,
    /// The marks it got: their shape and their part of the letter.
    given: Vec<(usize, usize)>,
    /// Nothing was on it.
    was_empty: bool,
    /// Those of them that are new shapes, not other forms of a shape that was there.
    inserted: Vec<usize>,
    /// The parts that stood on another form of the mark, or on one of these, each with what held it.
    followers: Vec<Hold>,
}

/// Why `letter` cannot get the mark whatever anchors its parts have: a mark that is on it would come over the new one.
pub(super) fn goes_under_another(look: &Look, letter: &Letter) -> Option<String> {
    let (font, data) = (look.font, look.data);
    let bare = |l: &Layer| l.is_source_layer() && look.state(letter, l) == State::Bare;
    if !font.glyph(&letter.name).is_some_and(|g| g.layers.iter().any(bare)) {
        return None;
    }
    letter.slots.iter().find_map(|&slot| {
        let mark = letter.parts.get(slot)?;
        let side = side_of(font, data, mark);
        let over = letter.parts.iter().enumerate().skip(slot.saturating_add(1)).take_while(|(_, p)| compose::is_mark(font, data, p));
        let mut others = over.filter(|(i, _)| !letter.slots.contains(i)).map(|(_, p)| p);
        let on = others.find(|other| {
            let its = side_of(font, data, other);
            side.is_none() || its.is_none() || side == its
        })?;
        Some(format!("`{on}` is on it already and would have to move, since it goes over `{mark}`"))
    })
}

impl<'l> Giving<'l> {
    /// For `letter`; its parts have in `font`, that of `pairs`, the anchors they are to get.
    pub fn new(look: &'l Look<'l>, font: &Font, pairs: &Pairs, letter: &'l Letter) -> Told<Self> {
        let data = look.data;
        let marks = letter.parts.iter().enumerate().map(|(i, p)| i > 0 && compose::is_mark(font, data, p)).collect();
        let said = said_marks(pairs, data, &letter.name, &letter.parts);
        let built = compose::composite_glyph_among(pairs, data, &letter.name, &letter.parts).map_err(|e| e.to_string())?;
        Ok(Giving { look, letter, marks, said, built, filled: Vec::new() })
    }

    pub fn letter(&self) -> &'l Letter {
        self.letter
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

    /// The ids of the layers that got the mark and held nothing before: the letter has a width there that it had not.
    pub fn had_nothing(&self) -> HashSet<String> {
        self.filled.iter().filter(|f| f.was_empty).map(|f| f.id.clone()).collect()
    }

    /// Gives `layer` of `glyph` the mark where it lacks it, each at its place. `aligning` is `font` with automatic alignment
    /// on ([`aligning`]), to ask where anchors put a part.
    pub fn fill(&mut self, font: &Font, aligning: &Font, glyph: &Glyph, layer: &mut Layer) -> Told<()> {
        let Some(composite) = self.built.layer(&layer.master) else { return Ok(()) };
        let state = self.look.state(self.letter, layer);
        let was = layer.clone();
        let mut followers = Vec::new();
        let given: Vec<(usize, usize)> = match state {
            State::Has | State::Drawn => return Ok(()),
            State::Empty => {
                layer.shapes.clone_from(&composite.shapes);
                layer.width = composite.width;
                if !layer.is_master_layer() {
                    self.stand_side_by_side(aligning, glyph, layer)?;
                }
                (0..layer.shapes.len()).filter(|i| self.is_mark(*i)).map(|i| (i, i)).collect()
            }
            State::Bare => {
                self.insert(layer);
                let seats = seats(&self.letter.parts, &layer.shapes);
                self.letter.slots.iter().filter_map(|&slot| Some((seats.get(slot).copied().flatten()?, slot))).collect()
            }
            State::Other => {
                let given = self.exchange(glyph, layer)?;
                followers = self.followers(glyph, &was, layer);
                given
            }
        };
        let mut on_anchors: Vec<usize> = followers.iter().map(|h| h.shape).collect();
        for &(shape, part) in &given {
            if let Some(at) = self.as_built(composite, layer, shape, part)
                && let Some(Shape::Component(c)) = layer.shapes.get_mut(shape)
            {
                c.transform = with_translation(&c.transform, at.x, at.y);
                if self.is_said(layer, part) {
                    continue;
                }
            }
            on_anchors.push(shape);
        }
        put_on_anchors(aligning, self.look.data, glyph, layer, &on_anchors)?;
        let moves: Vec<usize> = on_anchors.iter().copied().chain(given.iter().map(|(shape, _)| *shape)).collect();
        settle(font, self.look.data, glyph, layer, &was, &moves);
        let inserted = if state == State::Bare { given.iter().map(|(shape, _)| *shape).collect() } else { Vec::new() };
        let (parts, was_empty) = (part_names(layer), state == State::Empty);
        self.filled.push(Filled { id: layer.id.clone(), parts, was_empty, given, inserted, followers });
        Ok(())
    }

    /// Puts the parts of `layer` that are no marks where alignment has them, one after the other, and gives it their width: a
    /// layer between the masters is not as wide as one of them.
    fn stand_side_by_side(&self, aligning: &Font, glyph: &Glyph, layer: &mut Layer) -> Told<()> {
        let bases: Vec<usize> = (0..layer.shapes.len()).filter(|i| !self.is_mark(*i)).collect();
        let mut alone = layer.clone();
        alone.shapes = bases.iter().filter_map(|i| layer.shapes.get(*i).cloned()).collect();
        for shape in &mut alone.shapes {
            if let Shape::Component(c) = shape {
                c.info.alignment = Alignment::Default;
            }
        }
        let aligned = align::align_layer_cached(aligning, glyph, &alone, &mut AnchorCache::new(self.look.data)).map_err(|e| e.to_string())?;
        let aligned = aligned.unwrap_or(alone);
        layer.width = aligned.width;
        for (at, from) in bases.into_iter().zip(&aligned.shapes) {
            if let (Some(Shape::Component(to)), Shape::Component(from)) = (layer.shapes.get_mut(at), from) {
                to.transform = from.transform;
            }
        }
        Ok(())
    }

    /// The parts of `was`, a layer of `glyph`, that stood on a shape that has another glyph on `layer`, or on such a part.
    fn followers(&self, glyph: &Glyph, was: &Layer, layer: &Layer) -> Vec<Hold> {
        let mut on: Vec<usize> = was.shapes.iter().zip(&layer.shapes).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect();
        let mut out = Vec::new();
        for hold in align::held_by(self.look.font, self.look.data, glyph, was).unwrap_or_default() {
            let stands = hold.by.first().is_some_and(|step| on.contains(&step.shape));
            // Another form is given its place itself, or keeps the one it has.
            if stands && !on.contains(&hold.shape) {
                on.push(hold.shape);
                out.push(hold);
            }
        }
        out
    }

    /// Puts the mark among the components of a layer that holds the rest of the letter, after the part it follows.
    fn insert(&self, layer: &mut Layer) {
        for &slot in &self.letter.slots {
            let before = seats(self.letter.parts.get(..slot).unwrap_or_default(), &layer.shapes).last().copied().flatten();
            let at = before.map_or(layer.shapes.len(), |i| i.saturating_add(1)).min(layer.shapes.len());
            layer.shapes.insert(at, Shape::Component(Component::new(self.part(slot), 0.0, 0.0)));
        }
    }

    /// Points the other forms of the mark on `layer`, one of `glyph`, at the form of this letter. Gives those that nobody
    /// placed by hand.
    fn exchange(&self, glyph: &Glyph, layer: &mut Layer) -> Told<Vec<(usize, usize)>> {
        let mut slots = self.letter.slots.iter().copied();
        let Some(mut slot) = slots.next() else { return Ok(Vec::new()) };
        if layer.shapes.len() > MAX_EXCHANGED {
            return Err(format!("it has more than {MAX_EXCHANGED} parts"));
        }
        let form = self.part(slot).to_string();
        let is_form = |shape: &Shape| matches!(shape, Shape::Component(c) if self.look.is_form(&c.glyph));
        let forms: Vec<usize> = layer.shapes.iter().enumerate().filter(|(_, shape)| is_form(shape)).map(|(i, _)| i).collect();
        let by_hand = placed_for_any_drawing(self.look.font, glyph, layer, &forms, &mut AnchorCache::new(self.look.data));
        let mut given = Vec::new();
        for i in forms {
            if let Some(Shape::Component(c)) = layer.shapes.get_mut(i) {
                c.glyph.clone_from(&form);
            }
            if !by_hand.contains(&i) {
                given.push((i, slot));
            }
            slot = slots.next().unwrap_or(slot);
        }
        Ok(given)
    }

    /// Whether the other letters say where the mark `part` goes on `layer`: they say it for the masters, not for a place
    /// between them.
    fn is_said(&self, layer: &Layer, part: usize) -> bool {
        let between = !layer.is_master_layer() && layer.info.attrs.coordinates.values().any(Option::is_some);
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

    /// Turns alignment off on those of the layers `ids` of `glyph`, the letter, that were not given the mark: the anchors its
    /// parts got would move something there.
    pub fn keep_the_rest(&self, glyph: &mut Glyph, ids: &HashSet<String>) {
        for layer in glyph.layers.iter_mut().filter(|l| ids.contains(&l.id) && self.filled(&l.id).is_none()) {
            turn_off(layer);
        }
    }

    fn filled(&self, id: &str) -> Option<&Filled> {
        self.filled.iter().find(|f| f.id == id)
    }

    /// What is otherwise on `now` than on `was` and should not be: a part that is no given mark and stood on none, or the
    /// width. A layer that was empty had neither.
    fn first_change(&self, was: &Layer, now: &Layer) -> Option<String> {
        if was.shapes.is_empty() {
            return None;
        }
        let filled = self.filled(&now.id);
        let inserted = |shape: &usize| filled.is_some_and(|f| f.inserted.contains(shape));
        let may_move =
            |shape: &usize| filled.is_some_and(|f| f.given.iter().any(|(s, _)| s == shape) || f.followers.iter().any(|h| h.shape == *shape));
        for (old, new) in (0..now.shapes.len()).filter(|shape| !inserted(shape)).enumerate() {
            let (Some((a, _)), Some((b, _))) = (placing(was, old), placing(now, new)) else { continue };
            if !may_move(&new) && apart(a, b, ROUNDING) {
                return Some(format!("`{}`", glyph_of(now, new)));
            }
        }
        ((now.width - was.width).abs() > ROUNDING).then(|| "the width".to_string())
    }

    /// Refuses the letter where it is not as the module doc says in `result`, the font with the marks as it will be stored.
    /// Else says what drawing it waits for, if it does. `aligning` is `result` with automatic alignment on, and `forms` the
    /// letters that got the mark with the form each has.
    pub fn check(&self, result: &Font, aligning: &Font, forms: &HashMap<String, String>) -> Told<Option<String>> {
        let name = &self.letter.name;
        let change = Change::Marks(forms);
        let Some(glyph) = result.glyph(name) else { return Err(format!("there is no glyph `{name}`")) };
        let old = |id: &str| self.look.font.glyph(name).and_then(|g| g.layers.iter().find(|l| l.id == id));
        let mut waits: Vec<(&str, String)> = Vec::new();
        for layer in &glyph.layers {
            let wanted = self.filled(&layer.id).map(|f| f.parts.clone()).or_else(|| old(&layer.id).map(part_names));
            if wanted.is_some_and(|wanted| !wanted.is_empty() && wanted != part_names(layer)) {
                let at = layer_name(result, layer);
                return Err(match layer_recipe(layer) {
                    Some(_) => format!("it has an automatic layer whose recipe has other parts ({at})"),
                    None => format!("its parts would change ({at})"),
                });
            }
            if let Some(filled) = self.filled(&layer.id) {
                let mut on = align::holds_in_place(aligning, self.look.data, glyph, layer).map_err(|e| e.to_string())?;
                on.retain(|h| placing(layer, h.shape).is_some_and(|(at, _)| !apart(at, h.at, SAME)));
                for &(shape, part) in &filled.given {
                    if on.iter().any(|h| h.shape == shape) {
                        continue;
                    }
                    match self.off_anchors(result, glyph, layer, shape, part) {
                        Some(Off::AsOthers) => {}
                        Some(Off::Waits) => {
                            let wait = (self.part(self.base_of(part)), layer_name(result, layer));
                            if !waits.contains(&wait) {
                                waits.push(wait);
                            }
                        }
                        None => return Err(self.why(result, layer, part)),
                    }
                }
                if let Some(was) = old(&layer.id)
                    && let Some(lost) = filled.followers.iter().find_map(|h| Lost::of(&change, name, h, &on, result, was, layer))
                {
                    return Err(format!("`{}` {}", lost.part, lost.told()));
                }
            } else if let Some(was) = old(&layer.id).filter(|was| !was.is_backup_layer() && was.shapes.len() == layer.shapes.len())
                && let Some(before) = self.look.font.glyph(name)
            {
                let held = align::held_by(self.look.font, self.look.data, before, was).unwrap_or_default();
                if !held.is_empty() {
                    let on = align::holds_in_place(aligning, self.look.data, glyph, layer).map_err(|e| e.to_string())?;
                    if let Some(lost) = held.iter().find_map(|h| Lost::of(&change, name, h, &on, result, was, layer)) {
                        return Err(format!("`{}` {}", lost.part, lost.told()));
                    }
                }
            }
            if let Some(what) = old(&layer.id).and_then(|was| self.first_change(was, layer)) {
                return Err(format!("{what} would change ({})", layer_name(result, layer)));
            }
        }
        let waits = waits.first().map(|(base, _)| {
            let layers: Vec<&str> = waits.iter().filter(|(b, _)| b == base).map(|(_, layer)| layer.as_str()).collect();
            format!("it waits for the drawing of `{base}` ({})", layers.join(", "))
        });
        Ok(waits)
    }

    /// How the mark `part`, which no anchor holds, stands as in the letter built anew; `None` where it does not, or where
    /// nothing says that this is on the letter.
    fn off_anchors(&self, font: &Font, glyph: &Glyph, layer: &Layer, shape: usize, part: usize) -> Option<Off> {
        let built = self.built.layer(&layer.master).and_then(|composite| self.as_built(composite, layer, shape, part));
        if !placing(layer, shape).zip(built).is_some_and(|((at, _), built)| !apart(at, built, SAME)) {
            return None;
        }
        if self.is_said(layer, part) {
            return Some(Off::AsOthers);
        }
        (component_alignment(font, self.look.data, glyph, layer, shape).is_some() && self.will_hold(font, layer, part)).then_some(Off::Waits)
    }

    /// Whether the base of the mark `part` has no drawing yet and gets an anchor for the mark with its first outline: the
    /// default ones, which a layer gets that has none, neither its own nor from its parts
    /// ([`glyphcraft_components::first_places::follow_drawings`]). A base with only an open outline counts as drawn.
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
        if self.will_hold(font, layer, part) {
            return format!("`{base}` has no drawing yet, and `{mark}` would not follow it, since automatic alignment is off ({at})");
        }
        if !self.targets(font, layer, part).is_empty() {
            let locked = if locked(base) { " and is locked" } else { "" };
            return format!("`{base}` has no anchor that holds `{mark}`{locked}, and no other letter says where it goes ({at})");
        }
        if locked(mark) {
            return format!("`{mark}` has no anchor of its own and is locked: give it its anchor first");
        }
        format!("`{mark}` has no anchor of its own: give it its anchor first")
    }
}

/// Puts those of `shapes` that find an anchor on it, each after what is before it, and leaves every other part of `layer`
/// where it stands. `aligning` is the font with automatic alignment on.
fn put_on_anchors(aligning: &Font, data: &GlyphData, glyph: &Glyph, layer: &mut Layer, shapes: &[usize]) -> Told<()> {
    let mut still = layer.clone();
    for (i, shape) in still.shapes.iter_mut().enumerate() {
        if let Shape::Component(c) = shape
            && !shapes.contains(&i)
            && !align::is_pixel_glyph(&c.glyph)
        {
            c.info.alignment = Alignment::Disabled;
        }
    }
    let aligned = align::align_layer_cached(aligning, glyph, &still, &mut AnchorCache::new(data)).map_err(|e| e.to_string())?;
    let aligned = aligned.unwrap_or(still);
    for hold in align::held_by(aligning, data, glyph, &aligned).map_err(|e| e.to_string())? {
        if let (Some(Shape::Component(to)), Some(Shape::Component(from))) = (layer.shapes.get_mut(hold.shape), aligned.shapes.get(hold.shape)) {
            to.transform = from.transform;
        }
    }
    Ok(())
}

/// `font` with automatic alignment on.
pub(super) fn aligning(font: &Font) -> Font {
    let mut out = font.clone();
    if out.info.settings.disables_automatic_alignment == Some(true) {
        Arc::make_mut(&mut out.info).settings.disables_automatic_alignment = None;
    }
    out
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

/// The glyphs of the shapes of `layer`, in order; nothing for a shape that is no component.
fn part_names(layer: &Layer) -> Vec<String> {
    let name = |shape: &Shape| if let Shape::Component(c) = shape { c.glyph.clone() } else { String::new() };
    layer.shapes.iter().map(name).collect()
}

/// Where the component `shape` of `layer` is, and how it is turned and scaled.
pub(super) fn placing(layer: &Layer, shape: usize) -> Option<(Point, [f64; 4])> {
    let Some(Shape::Component(c)) = layer.shapes.get(shape) else { return None };
    let [a, b, c, d, x, y] = c.affine().as_coeffs();
    Some((Point::new(x, y), [a, b, c, d]))
}

/// Turns alignment off for the parts of `layer`, which was `was`, where it would move one, those in `moves` from the place
/// they got, or change the width. A layer that was empty has no width of its own to keep.
fn settle(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &mut Layer, was: &Layer, moves: &[usize]) {
    let Some(aligned) = align::align_layer_cached(font, glyph, layer, &mut AnchorCache::new(data)).ok().flatten() else { return };
    let changes = |shape: usize| {
        let by = if moves.contains(&shape) { SAME } else { ROUNDING };
        placing(layer, shape).zip(placing(&aligned, shape)).is_some_and(|((a, _), (b, _))| apart(a, b, by))
    };
    let width = !was.shapes.is_empty() && (aligned.width - was.width).abs() > ROUNDING;
    if width || (0..layer.shapes.len()).any(changes) {
        turn_off(layer);
    }
}

/// The glyph of the component `shape`, for messages.
pub(super) fn glyph_of(layer: &Layer, shape: usize) -> &str {
    if let Some(Shape::Component(c)) = layer.shapes.get(shape) { &c.glyph } else { "a component" }
}

/// Whether two places are more than `by` from each other, across or up.
pub(super) fn apart(a: Point, b: Point, by: f64) -> bool {
    (a.x - b.x).abs() > by || (a.y - b.y).abs() > by
}
