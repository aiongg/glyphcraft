//! What is open inside the held letter of Edit: the original of a copy that stands in it, as an accent in é or a serif on n, edited
//! where the copy stands. The line goes on holding the letter. A copy in what is open opens one level deeper.
//!
//! [`Part`] says what is open and is in the state; where that stands in the letter is worked out from the font ([`walk`]), each time
//! somebody asks.
//!
//! A copy that is no picture of its original, such as a serif that is bent to a leaning stem, can't be drawn on where it stands. Its
//! original shows alone: as it is drawn, with its origin at the node the copy is on ([`stands_alone`]).
//!
//! Which of the two it is ([`opens`]) is asked when a copy is opened and at each other weight, not while one draws: a serif whose
//! end is dragged off the stem would jump in one's hand. In between it stays as it is, also while it has no place.

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_components::placed::{At, Opens, PlacedCopy, attached_copies, copy_at, has_inverse, opens, stands_alone};
use glyphcraft_geom::Affine;
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, Shape};

use crate::names::Names;

/// How many levels deep one can go: marks on marks on marks end long before.
pub const MAX_DEPTH: usize = 8;

/// A copy of a glyph whose original is asked for.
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
    /// The original, by which the copy is found where the order of the shapes or of the hints is another one.
    pub base: Arc<str>,
}

/// The original that the copy at `at` names, which may have no place.
fn named(layer: &Layer, at: At) -> Option<&str> {
    match at {
        At::Shape(shape) => match layer.shapes.get(shape)? {
            Shape::Component(component) => Some(component.glyph.as_str()),
            _ => None,
        },
        At::Hint(hint) => Some(used_glyph(layer.info.hints.get(hint)?)?.1),
    }
}

impl Step {
    /// Where the copy is in `layer`: at its place, else at that of the only one there of the same original.
    fn find(&self, layer: &Layer) -> Option<At> {
        let is = |at: At| named(layer, at) == Some(&*self.base);
        if is(self.at) {
            return Some(self.at);
        }
        let all: Vec<At> = match self.at {
            At::Shape(_) => (0..layer.shapes.len()).map(At::Shape).collect(),
            At::Hint(_) => (0..layer.info.hints.len()).map(At::Hint).collect(),
        };
        let mut same = all.into_iter().filter(|at| is(*at));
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
    /// The master at which the levels were asked last how they open.
    asked: String,
    /// What each level answered: `true` for one that shows alone.
    alone: Vec<bool>,
}

impl Part {
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The glyph that is open.
    pub fn glyph(&self) -> Option<&Arc<str>> {
        self.steps.last().map(|step| &step.base)
    }

    /// The master at which the levels were asked last how they open. There a copy that can't be fitted for the moment, as a shape that
    /// was emptied to be drawn again, keeps its last place.
    pub fn asked(&self) -> &str {
        &self.asked
    }

    /// Whether what is open shows alone, or stands in a glyph that does.
    pub fn is_alone(&self) -> bool {
        self.alone.contains(&true)
    }

    /// The drawing of the letter `root` that the first copy is in, at the master `master`.
    fn layer_in<'f>(&self, root: &'f Glyph, master: &str) -> Option<&'f Layer> {
        let own = self
            .layer
            .as_deref()
            .and_then(|id| root.layers.iter().find(|layer| layer.id == id && (layer.master == master || layer.is_for_all_masters())));
        own.or_else(|| root.layer(master))
    }

    /// The copy `wanted` open in the letter `root` of a line at `master`: one level more where it is in what is `open` already,
    /// whose levels stay as they are, else in its place. `None` where neither is its host, and where that has no such copy that opens
    /// inside the letter at this weight. `data`: as in [`Part::tended`].
    pub(crate) fn opened(open: Option<&Part>, wanted: &PartAt, font: &Font, root: &str, master: &str, data: Option<&GlyphData>) -> Option<Part> {
        let deeper = open.filter(|part| part.glyph() == Some(&wanted.host));
        if deeper.is_none() && *root != *wanted.host {
            return None;
        }
        let own = (wanted.layer != master).then(|| wanted.layer.clone());
        let new = || Part { layer: own, steps: Vec::new(), asked: master.to_string(), alone: Vec::new() };
        let mut part = deeper.cloned().unwrap_or_else(new);
        if part.steps.len() >= MAX_DEPTH {
            return None;
        }
        part.steps.push(Step { at: wanted.at, base: Arc::clone(&wanted.base) });
        let Walk { steps, alone, .. } = way(&part, font, root, master, Asked { kept: &part.alone, data }, &fit(font));
        (steps.len() == part.steps.len()).then_some(Part { alone, ..part })
    }

    /// One level less: `None` when nothing is open then.
    pub(crate) fn closed(mut self) -> Option<Part> {
        let levels = self.steps.len().saturating_sub(1);
        self.cut(levels);
        (!self.steps.is_empty()).then_some(self)
    }

    fn cut(&mut self, levels: usize) {
        self.steps.truncate(levels);
        self.alone.truncate(levels);
    }

    /// The levels that `font` still has in the letter `root` of a line at `master`. At another weight than before each is asked anew
    /// whether it opens in place or alone. Where a glyph on the way has no drawing there, which says nothing about its copies, all of them
    /// stay, and so they do at the same weight while one of them has no place: what is drawn next goes into it, not into the letter.
    /// `data`: the glyph data of the font; without it every copy counts as one of a glyph that has no place in text.
    pub(crate) fn tended(self, font: &Font, root: &str, master: &str, data: Option<&GlyphData>) -> Option<Part> {
        let same = self.asked == master;
        let kept: &[bool] = if same { &self.alone } else { &[] };
        let Walk { steps, alone, lacks, unplaced, .. } = way(&self, font, root, master, Asked { kept, data }, &fit(font));
        if lacks || (unplaced && same) {
            return Some(self);
        }
        let has = |id: &String| {
            font.glyph(root)
                .is_some_and(|root| root.layers.iter().any(|layer| layer.id == *id && (layer.master == master || layer.is_for_all_masters())))
        };
        let layer = self.layer.filter(has);
        (!steps.is_empty()).then(|| Part { layer, steps, asked: master.to_string(), alone })
    }

    /// The levels whose glyphs `font` has at all.
    pub(crate) fn known(mut self, font: &Font) -> Option<Part> {
        let there = self.steps.iter().take_while(|step| font.glyph(&step.base).is_some()).count();
        self.cut(there);
        (!self.steps.is_empty()).then_some(self)
    }

    /// The levels whose glyphs are still there, by the names they have now.
    pub(crate) fn renamed(mut self, names: &Names<'_>) -> Option<Part> {
        let steps = std::mem::take(&mut self.steps);
        self.steps = steps.into_iter().map_while(|step| Some(Step { base: names.follow(step.base)?, ..step })).collect();
        self.cut(self.steps.len());
        (!self.steps.is_empty()).then_some(self)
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
    /// Which of the steps show alone.
    pub alone: Vec<bool>,
    /// It ended at a glyph without a drawing at the master, which says nothing about its copies.
    pub lacks: bool,
    /// It ended at a copy that is there and has no place, such as one that can't be fitted.
    pub unplaced: bool,
}

/// The attachments of one drawing, each with its place.
pub type Attached = Rc<Vec<(At, PlacedCopy)>>;

/// Who fits the attachments of a drawing. For the place of one all of them are fitted, so who asks often keeps them.
pub type Fit<'a> = dyn Fn(&Glyph, &Layer) -> Attached + 'a;

fn fit(font: &Font) -> impl Fn(&Glyph, &Layer) -> Attached + '_ {
    move |_, layer| Rc::new(attached_copies(font, layer))
}

/// How the copies on the way show.
#[derive(Clone, Copy)]
struct Asked<'a> {
    /// The levels that were asked before, as they answered: alone where it is `true`. They keep to that.
    kept: &'a [bool],
    /// For the others.
    data: Option<&'a GlyphData>,
}

/// An original as it shows on the way.
struct Shown {
    glyph: String,
    /// Its units to those of the letter.
    by: Affine,
    hangs: Vec<String>,
    alone: bool,
}

impl Asked<'_> {
    /// How the original of the copy that is open in `host` shows; `None` where it has no place, and for one that opens in the line.
    fn shows(self, font: &Font, host: &Host<'_>, level: usize, fit: &Fit<'_>) -> Option<Shown> {
        let over = || {
            let copy = match host.at {
                At::Shape(_) => copy_at(font, host.layer, host.at)?,
                At::Hint(_) => {
                    let all = fit(host.glyph, host.layer);
                    all.iter().find(|(at, _)| *at == host.at).map(|(_, copy)| copy.clone())?
                }
            };
            // Several levels can shrink to nothing where each one alone does not.
            let by = host.by * copy.by;
            has_inverse(by).then_some(Shown { glyph: copy.glyph, by, hangs: copy.hangs, alone: false })
        };
        let alone = || {
            let copy = stands_alone(font, host.layer, host.at)?;
            let by = copy.by(host.by);
            has_inverse(by).then_some(Shown { glyph: copy.glyph, by, hangs: copy.hangs, alone: true })
        };
        match self.kept.get(level) {
            Some(false) => over(),
            Some(true) => alone(),
            None => match self.data.map_or(Opens::InPlace, |data| opens(font, data, host.layer, host.at)) {
                Opens::InPlace => over().or_else(alone),
                Opens::Alone => alone(),
                Opens::InLine => None,
            },
        }
    }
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

/// The way through `part` in the letter `root` of a line that stands at `master`, each level as it answered last.
pub fn walk<'f>(part: &Part, font: &'f Font, root: &str, master: &str, fit: &Fit<'_>) -> Walk<'f> {
    way(part, font, root, master, Asked { kept: &part.alone, data: None }, fit)
}

fn way<'f>(part: &Part, font: &'f Font, root: &str, master: &str, asked: Asked<'_>, fit: &Fit<'_>) -> Walk<'f> {
    let count = part.steps.len();
    let mut walk = Walk {
        hosts: Vec::with_capacity(count),
        steps: Vec::with_capacity(count),
        by: Affine::IDENTITY,
        hangs: Vec::new(),
        alone: Vec::with_capacity(count),
        lacks: false,
        unplaced: false,
    };
    let mut host = font.glyph(root).and_then(|root| Some((&**root, part.layer_in(root, master)?)));
    for (level, step) in part.steps.iter().enumerate() {
        let Some((glyph, layer)) = host else {
            walk.lacks = true;
            break;
        };
        let Some(at) = step.find(layer).filter(|_| font.glyph(&step.base).is_some()) else { break };
        let here = Host { glyph, layer, at, by: walk.by };
        let Some(shown) = asked.shows(font, &here, level, fit) else {
            walk.unplaced = true;
            break;
        };
        host = font.glyph(&shown.glyph).and_then(|original| Some((&**original, drawn(font, layer, at, &shown.glyph)?)));
        walk.hosts.push(here);
        walk.alone.push(shown.alone);
        (walk.by, walk.hangs) = (shown.by, shown.hangs);
        walk.steps.push(Step { at, base: Arc::from(shown.glyph) });
    }
    walk
}
