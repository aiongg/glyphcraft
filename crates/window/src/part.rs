//! What is open inside the held letter of Edit: the original of a copy that stands in it, as an accent in é, edited where the copy
//! stands. The line goes on holding the letter. A copy in what is open opens one level deeper.
//!
//! [`Part`] says what is open and is in the state; where that stands in the letter is worked out from the font ([`walk`]), each time
//! somebody asks.

use std::sync::Arc;

use glyphcraft_components::placed::{At, PlacedCopy, copy_at, has_inverse};
use glyphcraft_geom::Affine;
use glyphcraft_model::{Font, Glyph, Layer, Shape};

use crate::names::Names;

/// How many levels deep one can go: marks on marks on marks end long before.
pub const MAX_DEPTH: usize = 8;

/// A copy of a glyph that is asked for in place.
#[derive(Clone, Debug, PartialEq)]
pub struct PartAt {
    /// The glyph the copy is in: the held letter, what is open in it, or another letter, which is brought first.
    pub host: Arc<str>,
    /// The layer of `host`, by its id.
    pub layer: String,
    pub at: At,
    /// The original of the copy.
    pub base: Arc<str>,
}

/// One level: a copy in the glyph over it.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub at: At,
    /// The original, by which the copy is found where the order of the shapes is another one.
    pub base: Arc<str>,
}

impl Step {
    /// The copy in `layer`: at its place, else the only one there of the same original.
    fn find(&self, font: &Font, layer: &Layer) -> Option<(At, PlacedCopy)> {
        let is = |copy: &PlacedCopy| *copy.glyph == *self.base;
        if let Some(copy) = copy_at(font, layer, self.at).filter(is) {
            return Some((self.at, copy));
        }
        let all: Vec<At> = match self.at {
            At::Shape(_) => (0..layer.shapes.len()).map(At::Shape).collect(),
            At::Hint(_) => (0..layer.info.hints.len()).map(At::Hint).collect(),
        };
        let mut same = all.into_iter().filter_map(|at| Some((at, copy_at(font, layer, at)?))).filter(|(_, copy)| is(copy));
        let only = same.next()?;
        same.next().is_none().then_some(only)
    }
}

/// What is open inside the held letter, from the copy in it on; the letter itself is what the line has.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// A drawing of the letter other than the master's that the first copy is in. It counts while the line stands at its master.
    layer: Option<String>,
    /// Never empty.
    steps: Vec<Step>,
}

impl Part {
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The glyph that is open.
    pub fn glyph(&self) -> Option<&Arc<str>> {
        self.steps.last().map(|step| &step.base)
    }

    /// The drawing of the letter `root` that the first copy is in, at the master `master`.
    fn layer_in<'f>(&self, root: &'f Glyph, master: &str) -> Option<&'f Layer> {
        let own = self.layer.as_deref().and_then(|id| root.layers.iter().find(|layer| layer.id == id && layer.master == master));
        own.or_else(|| root.layer(master))
    }

    /// The copy `wanted` open in the letter `root` of a line at `master`: one level more where it is in what is `open` already,
    /// else in its place. `None` where neither is its host, and where that has no such copy with a place at this weight.
    pub(crate) fn opened(open: Option<&Part>, wanted: &PartAt, font: &Font, root: &str, master: &str) -> Option<Part> {
        let deeper = open.filter(|part| part.glyph() == Some(&wanted.host));
        if deeper.is_none() && *root != *wanted.host {
            return None;
        }
        let own = (wanted.layer != master).then(|| wanted.layer.clone());
        let mut part = deeper.cloned().unwrap_or(Part { layer: own, steps: Vec::new() });
        if part.steps.len() >= MAX_DEPTH {
            return None;
        }
        part.steps.push(Step { at: wanted.at, base: Arc::clone(&wanted.base) });
        (walk(&part, font, root, master).steps.len() == part.steps.len()).then_some(part)
    }

    /// One level less: `None` when nothing is open then.
    pub(crate) fn closed(mut self) -> Option<Part> {
        self.steps.pop();
        (!self.steps.is_empty()).then_some(self)
    }

    /// The levels that `font` still has in the letter `root` of a line at `master`. Where a glyph on the way has no drawing there,
    /// which says nothing about its copies, all of them stay.
    pub(crate) fn tended(self, font: &Font, root: &str, master: &str) -> Option<Part> {
        let walk = walk(&self, font, root, master);
        if walk.lacks {
            return Some(self);
        }
        let steps = walk.steps;
        let has = |id: &String| font.glyph(root).is_some_and(|root| root.layers.iter().any(|layer| layer.id == *id && layer.master == master));
        let layer = self.layer.filter(has);
        (!steps.is_empty()).then_some(Part { layer, steps })
    }

    /// The levels whose glyphs `font` has at all.
    pub(crate) fn known(mut self, font: &Font) -> Option<Part> {
        let there = self.steps.iter().take_while(|step| font.glyph(&step.base).is_some()).count();
        self.steps.truncate(there);
        (!self.steps.is_empty()).then_some(self)
    }

    /// The levels whose glyphs are still there, by the names they have now.
    pub(crate) fn renamed(self, names: &Names<'_>) -> Option<Part> {
        let steps: Vec<Step> = self.steps.into_iter().map_while(|step| Some(Step { base: names.follow(step.base)?, ..step })).collect();
        (!steps.is_empty()).then_some(Part { steps, layer: self.layer })
    }
}

/// A glyph on the way, with the copy in it that is open.
pub struct Host<'f> {
    pub glyph: &'f Glyph,
    pub layer: &'f Layer,
    pub at: At,
    /// Its units to those of the letter.
    pub by: Affine,
}

/// The way from a letter through the copies of a [`Part`], as far as the font has them.
pub struct Walk<'f> {
    /// The letter, then each original that has a further one open in it.
    pub hosts: Vec<Host<'f>>,
    /// Those that were found, where they are now.
    pub steps: Vec<Step>,
    /// The units of the last original to those of the letter.
    pub by: Affine,
    /// The anchors of the last original that its place comes from.
    pub hangs: Vec<String>,
    /// It ended at a glyph without a drawing at the master, which says nothing about its copies.
    pub lacks: bool,
}

/// The drawing that a copy in `layer` shows of its original, which has copies of its own.
fn drawn<'f>(font: &'f Font, layer: &Layer, at: At, original: &str) -> Option<&'f Layer> {
    let original = font.glyph(original)?;
    let pinned = match at {
        At::Shape(shape) => match layer.shapes.get(shape)? {
            Shape::Component(component) => component.pinned_layer(original),
            _ => None,
        },
        At::Hint(_) => None,
    };
    pinned.or_else(|| original.layer(&layer.master))
}

/// The way through `part` in the letter `root` of a line that stands at `master`.
pub fn walk<'f>(part: &Part, font: &'f Font, root: &str, master: &str) -> Walk<'f> {
    let (hosts, steps) = (Vec::with_capacity(part.steps.len()), Vec::with_capacity(part.steps.len()));
    let mut walk = Walk { hosts, steps, by: Affine::IDENTITY, hangs: Vec::new(), lacks: false };
    let mut host = font.glyph(root).and_then(|root| Some((&**root, part.layer_in(root, master)?)));
    for step in &part.steps {
        let Some((glyph, layer)) = host else {
            walk.lacks = true;
            break;
        };
        let Some((at, copy)) = step.find(font, layer) else { break };
        let by = walk.by * copy.by;
        // Several levels can shrink to nothing where each one alone does not.
        if !has_inverse(by) {
            break;
        }
        walk.hosts.push(Host { glyph, layer, at, by: walk.by });
        host = font.glyph(&copy.glyph).and_then(|original| Some((&**original, drawn(font, layer, at, &copy.glyph)?)));
        (walk.by, walk.hangs) = (by, copy.hangs);
        walk.steps.push(Step { at, base: Arc::from(copy.glyph) });
    }
    walk
}
