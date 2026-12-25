//! What the fields of the steps offer that find their glyphs: the shapes, the accents and the parts of the font. A list is
//! worked out once for each state of the font, not in every pass: a font may have tens of thousands of glyphs.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_model::attach::{is_brush_name, is_cap_name, is_segment_name};

use crate::places::PlaceCx;
use crate::places::change::plan;
use crate::places::change::steps::{CORNER, Kind, Step};
use crate::places::kit::panel::Choice;
use crate::places::shared::cell;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind as Letter;

/// Most lists that are kept: one for each field of the steps, and some for parts that were looked at before.
const KEPT: usize = 64;

/// What a field names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What<'a> {
    /// Corner shapes and caps.
    Shape,
    Accent,
    /// The parts that glyphs use.
    From,
    /// What can take the place of this part.
    To(&'a str),
}

/// What a glyph is as a part: one takes only the place of another of its sort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Corner,
    Cap,
    Segment,
    Brush,
    Glyph,
}

impl Sort {
    pub fn of(name: &str) -> Sort {
        if is_corner_name(name) {
            Sort::Corner
        } else if is_cap_name(name) {
            Sort::Cap
        } else if is_segment_name(name) {
            Sort::Segment
        } else if is_brush_name(name) {
            Sort::Brush
        } else {
            Sort::Glyph
        }
    }
}

/// Whether `name` is the name of a corner shape: the prefix and at least one more character.
pub fn is_corner_name(name: &str) -> bool {
    name.len() > CORNER.len() && name.starts_with(CORNER)
}

/// What a field shows.
#[derive(Clone)]
pub struct Offer {
    /// The names in the order of the font's lists. One that is set and not among them comes first.
    pub choices: Rc<Vec<Choice<Arc<str>>>>,
    /// The one there is, when there is only one.
    only: Option<Arc<str>>,
    /// The name that is set can't be used: the font has no such glyph, or it is of another sort.
    pub bad: bool,
}

/// The state of the font and the language the lists are of.
type State = (u64, u64, Option<u64>);

#[derive(Default)]
pub struct Lists {
    of: Option<State>,
    /// By the field, the part it is for, and the name that is set beside the ones it offers.
    made: HashMap<(u8, String, String), Offer>,
    /// How many glyphs use each part.
    used: Option<Rc<HashMap<String, usize>>>,
}

impl Lists {
    /// What the field `what` offers that stands at `now`; empty for one that is not set.
    pub fn offer(&mut self, what: What<'_>, now: &str, cx: &PlaceCx<'_>) -> Offer {
        let doc = &cx.view.doc;
        let state = (doc.id, doc.revision, cx.app.tongue.generation());
        // What is dragged in the font changes it in every pass.
        let stays = cx.changing() && self.of.is_some_and(|(id, ..)| id == doc.id);
        if self.of != Some(state) && !stays {
            *self = Lists { of: Some(state), ..Lists::default() };
        }
        let there = doc.font.glyph(now).is_some();
        let (offered, bad) = match what {
            What::Shape => (there && is_shape(now), true),
            What::Accent => (is_accent(doc, now), true),
            // A part that no glyph uses any more is still one that could be replaced.
            What::From => (there && self.used(&doc.font).contains_key(now), !there),
            What::To(from) => (there && replaces(now, from), true),
        };
        let beside = if offered { "" } else { now };
        let (nth, part) = match what {
            What::Shape => (0, ""),
            What::Accent => (1, ""),
            What::From => (2, ""),
            What::To(from) => (3, from),
        };
        let key = (nth, part.to_string(), beside.to_string());
        if let Some(offer) = self.made.get(&key) {
            return offer.clone();
        }
        let mut choices = self.choices(what, cx);
        let only = if let [(name, _)] = choices.as_slice() { Some(Arc::clone(name)) } else { None };
        let bad = bad && !beside.is_empty();
        if !beside.is_empty() {
            choices.insert(0, (beside.into(), Choice::new(beside.into(), beside).off(bad)));
        }
        let offer = Offer { choices: Rc::new(choices.into_iter().map(|(_, choice)| choice).collect()), only, bad };
        if self.made.len() >= KEPT {
            self.made.clear();
        }
        self.made.insert(key, offer.clone());
        offer
    }

    fn choices(&mut self, what: What<'_>, cx: &PlaceCx<'_>) -> Vec<(Arc<str>, Choice<Arc<str>>)> {
        let doc = &cx.view.doc;
        let names = || doc.order.entries.iter().map(|entry| &entry.name);
        let choice = |name: &Arc<str>, note: String| (Arc::clone(name), Choice::new(Arc::clone(name), &**name).note(note));
        // What the glyph looks like, which is also found by typing it.
        let signed = |name: &Arc<str>| choice(name, cell::sign(doc, name).filter(|sign| *sign != **name).unwrap_or_default());
        match what {
            What::Shape => {
                let mut shapes: Vec<&Arc<str>> = names().filter(|name| is_shape(name)).collect();
                shapes.sort_by_key(|name| is_cap_name(name));
                shapes.into_iter().map(|name| choice(name, String::new())).collect()
            }
            What::Accent => names().filter(|name| is_accent(doc, name)).map(signed).collect(),
            What::From => {
                let used = self.used(&doc.font);
                names().filter_map(|name| Some(choice(name, cx.app.tongue.count(*used.get(&**name)?)))).collect()
            }
            What::To(from) => names().filter(|name| replaces(name, from)).map(signed).collect(),
        }
    }

    fn used(&mut self, font: &Font) -> Rc<HashMap<String, usize>> {
        let count = || {
            let mut used: HashMap<String, usize> = HashMap::new();
            for glyph in font.glyphs.iter() {
                let parts: HashSet<&str> = plan::parts(glyph).collect();
                for part in parts {
                    match used.get_mut(part) {
                        Some(count) => *count += 1,
                        None => {
                            used.insert(part.to_string(), 1);
                        }
                    }
                }
            }
            Rc::new(used)
        };
        Rc::clone(self.used.get_or_insert_with(count))
    }

    /// Sets in a new `step` what can only be one thing.
    pub fn preset(&mut self, step: &mut Step, cx: &PlaceCx<'_>) {
        let mut only = |what: What<'_>| self.offer(what, "", cx).only.map(|name| name.to_string()).unwrap_or_default();
        match step.kind {
            Kind::Shape => step.part = only(What::Shape),
            Kind::Accent => step.part = only(What::Accent),
            Kind::Replace => {
                step.from = only(What::From);
                if !step.from.is_empty() {
                    step.part = only(What::To(&step.from));
                }
            }
            _ => {}
        }
    }
}

/// Whether `name` is the name of a shape that hangs at the end of a stem.
fn is_shape(name: &str) -> bool {
    is_corner_name(name) || is_cap_name(name)
}

fn is_accent(doc: &Doc, name: &str) -> bool {
    doc.order.entry(name).is_some_and(|entry| entry.kind == Letter::Mark)
}

/// Whether `name` can take the place of the part `from`.
pub fn replaces(name: &str, from: &str) -> bool {
    name != from && Sort::of(name) == Sort::of(from)
}
