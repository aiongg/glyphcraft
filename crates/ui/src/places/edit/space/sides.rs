//! What a side of a letter can do, and the commands that move one. A side is the side on the paper, whichever way the
//! letter is read.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_geom::expr::Expr;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, MAX_COORDINATE, param_flag};
use glyphcraft_spacing::{Field, derives_metrics_with, glyph_metric};
use serde_json::{Value, json};

use super::links::{self, Edge, Entered, Links};
use super::side_of;
use crate::places::shared::line::Side;
use crate::places::shared::scripts::script_of;
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;

/// As many drawn letters of one width make a font monospaced, when it does not say so itself.
const SAME_WIDTHS: usize = 26;

/// A difference between two sides that goes when one follows the other, in parts of the em.
const SMALL: f64 = 0.012;

/// How a letter is spaced.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Each side has its own room.
    Free,
    /// Every letter has one width: a side moves the drawing inside it.
    Mono,
    /// Nothing is drawn: there is a width and no sides.
    Empty,
    /// A mark that sits on a letter or has no width: it is not spaced.
    Mark,
    /// Made of parts that are aligned by themselves: it has the room of the first part.
    Aligned(Vec<String>),
    /// A character the font lacks.
    Missing,
}

impl Kind {
    /// Whether a number can be typed for the side. Beside where it moves: on a letter made of parts, which has the
    /// difference beyond the room of its parts.
    pub fn takes(&self, side: Side) -> bool {
        self.moves(side) || matches!(self, Kind::Aligned(_))
    }

    /// Whether the width can be typed: it is the sum of the letter and its sides.
    pub fn has_width(&self) -> bool {
        matches!(self, Kind::Free | Kind::Empty | Kind::Aligned(_))
    }

    /// Whether the side can be moved.
    pub fn moves(&self, side: Side) -> bool {
        match self {
            Kind::Free | Kind::Mono => true,
            Kind::Empty => side == Side::Right,
            Kind::Mark | Kind::Aligned(_) | Kind::Missing => false,
        }
    }
}

/// Whether the font keeps one width for every letter.
pub fn monospaced(font: &Font) -> bool {
    let said = ["postscriptIsFixedPitch", "isFixedPitch"].iter().filter_map(|name| font.info.params.get(name)).find_map(param_flag);
    if let Some(said) = said {
        return said;
    }
    let mut widths = font.glyphs.iter().filter_map(|g| g.layers.first()).filter(|l| !l.shapes.is_empty() && l.width > 0.0).map(|l| l.width);
    let Some(first) = widths.next() else { return false };
    let mut count = 1;
    for width in widths {
        if (width - first).abs() > 1e-6 {
            return false;
        }
        count += 1;
    }
    count >= SAME_WIDTHS
}

/// How the glyph `name` is spaced at `weight`. `stands` says that it takes room on its line.
pub fn kind(font: &Font, data: Option<&GlyphData>, weight: &Weight, name: &str, stands: bool, mono: bool) -> Kind {
    let Some(glyph) = font.glyph(name) else { return Kind::Missing };
    let drawn = links::sources(font, weight, name);
    let Some(layer) = drawn.iter().find_map(|id| links::layer(glyph, id)) else { return Kind::Missing };
    if !stands || layer.width <= 0.0 {
        Kind::Mark
    } else if derives_metrics_with(font, data, glyph, layer) {
        let mut bases = links::bases(font, data, weight, name).map_or_else(Vec::new, Vec::from);
        bases.dedup();
        Kind::Aligned(bases)
    } else if layer.shapes.is_empty() {
        Kind::Empty
    } else if mono {
        Kind::Mono
    } else {
        Kind::Free
    }
}

/// Whether a side of a letter joins its neighbour. Cursive anchors say so; in scripts whose letters join, so do the
/// names of their forms. `to_left` says that the letter is read from right to left, so it begins at its right side.
pub fn joined(font: &Font, weight: &Weight, name: &str, to_left: bool, side: Side) -> bool {
    let Some(glyph) = font.glyph(name) else { return false };
    let (start, end) = if to_left { (Side::Right, Side::Left) } else { (Side::Left, Side::Right) };
    let codes = || glyph.unicodes.iter().filter_map(|u| char::from_u32(*u));
    // The kashida joins on both sides.
    if codes().any(|c| c == '\u{640}') {
        return true;
    }
    let anchored = |anchor: &str| weight.sources().filter_map(|m| glyph.layer(m)).any(|l| l.anchors.iter().any(|a| a.name == anchor));
    if (side == start && anchored("entry")) || (side == end && anchored("exit")) {
        return true;
    }
    let plain = name.split('.').next().unwrap_or(name);
    let joining = to_left
        || font
            .glyph(plain)
            .is_some_and(|g| g.unicodes.iter().filter_map(|u| char::from_u32(*u)).any(|c| matches!(script_of(c), Some("Mongolian" | "Phags_Pa"))));
    joining
        && name.split('.').skip(1).any(|part| match part {
            "init" => side == end,
            "medi" => true,
            "fina" => side == start,
            _ => false,
        })
}

/// The font a change starts from: each step of a drag states the whole change from it.
#[derive(Clone)]
pub struct Base {
    pub font: Arc<Font>,
    pub data: Option<Arc<GlyphData>>,
    pub links: std::rc::Rc<Links>,
}

/// Those of `names` whose `side` can follow `root` from now on, each with the difference it keeps: a small one goes. And
/// whether some would have, but for following themselves.
pub fn joining(view: &View, links: &Links, mono: bool, root: &Edge, names: &[Arc<str>], side: Side) -> (Vec<(Edge, f64)>, bool) {
    let own = side_of(&view.own(&root.0), root.1);
    let kin = links.kin(&root.0, root.1);
    let free = |name: &str| view.weight().is_some_and(|w| kind(&view.doc.font, view.doc.data.as_deref(), w, name, true, mono) == Kind::Free);
    let mut edges: Vec<Edge> = names.iter().filter(|n| free(n)).map(|n| (Arc::clone(n), side)).filter(|e| !kin.contains(e)).collect();
    let some = !edges.is_empty();
    edges.retain(|(name, side)| !links.loops(name, Some(*side), root));
    let kept = |edge: Edge| {
        let off = (side_of(&view.own(&edge.0), side) - own).round();
        (edge, if off.abs() > view.em() * SMALL { off } else { 0.0 })
    };
    (edges.into_iter().map(kept).collect(), some)
}

/// The side a move of `(name, side)` goes to: letters that follow each other change together, so it is the one they
/// follow. A key that multiplies cannot be added to.
pub fn target(links: &Links, name: &str, side: Side) -> Edge {
    match links.of(name, side) {
        Some(link) if !link.scaled => links.root(name, side),
        _ => (name.into(), side),
    }
}

fn batch(label: &str, steps: Vec<Value>) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

/// `weight` with every drawing of the font in it, so that a change goes to all of them. A drawing that has the
/// widths of another one goes with that one.
pub fn every(font: &Font, weight: &Weight) -> Weight {
    let blend = font.masters.iter().map(|m| (m.id.clone(), 1.0)).collect();
    // Without a master or a place, `links::drawings` takes every drawing each letter has at the masters listed.
    Weight { blend, drawn: None, location: Vec::new(), ..weight.clone() }
}

/// Moves the drawing inside its width, to the right by `delta` units: one side gets the room that the other one gives. The
/// letters that follow either side go along.
pub fn slide(base: &Base, kind: &Kind, weight: &Weight, name: &str, delta: f64, label: &str) -> CommandRef {
    if *kind == Kind::Mono {
        return shift(base, kind, weight, name, Side::Left, delta, label);
    }
    let (font, links) = (&*base.font, &*base.links);
    let [left, right] = [Side::Left, Side::Right].map(|side| target(links, name, side));
    let here = |edge: &Edge| links::moved(font, weight, name, &edge.0).unwrap_or_default();
    let mut steps = Vec::new();
    if links.width(name).is_some() {
        if *left.0 != *name {
            links::free_width(font, links, &here(&left), &left.0, &mut steps);
        }
        links::shift_steps(font, links, weight, name, &left.0, left.1, delta, &mut steps);
        let on = links::reached(font, links, weight, name);
        let on: Vec<&str> = on.iter().map(String::as_str).collect();
        links::keep_width(font, links, name, &on, &mut steps);
        return batch(label, steps);
    }
    links::free_width(font, links, &here(&left), &left.0, &mut steps);
    if right.0 != left.0 {
        links::free_width(font, links, &here(&right), &right.0, &mut steps);
    }
    links::shift_steps(font, links, weight, name, &left.0, left.1, delta, &mut steps);
    links::shift_steps(font, links, weight, name, &right.0, right.1, -delta, &mut steps);
    batch(label, steps)
}

/// What a text typed into a number of a letter comes to.
#[derive(Clone, Debug, PartialEq)]
pub enum Taken {
    /// `named`: the text names letters, which are not followed.
    Number { value: f64, named: bool },
    /// So much beyond the room of its parts, or that number for a letter with room of its own.
    More(f64),
    /// The key of what is followed from now on.
    Link(String),
    /// It would follow itself.
    Loops,
    /// It can follow no other letter.
    Cannot,
    /// No number, and no letter of the font.
    Unknown,
}

/// What `text` comes to for a side of `name`, or its width with no side, at `weight`. What a key can hold is a link, if the
/// letter `can` follow another one there; any other sum counts now. `letter` gives the glyph for a character or a name.
pub fn take(base: &Base, weight: &Weight, name: &str, side: Option<Side>, text: &str, can: bool, letter: impl Fn(&str) -> Option<Arc<str>>) -> Taken {
    let on = side.unwrap_or(Side::Right);
    let count = |or: Taken| {
        let value = sum(&base.font, weight, side.map_or(Field::Width, links::field), text, &letter);
        value.map_or(or, |value| Taken::Number { value, named: text.contains(char::is_alphabetic) })
    };
    let entered = match side {
        Some(side) => links::read(text, side, &letter),
        None => links::read_width(text, &letter),
    };
    let entered = match entered {
        None => return count(Taken::Unknown),
        Some(Entered::Value(value)) => return Taken::Number { value, named: false },
        Some(Entered::More(more)) => return Taken::More(more),
        Some(link) => link,
    };
    let Some((to, key)) = entered.link(on) else { return Taken::Unknown };
    // A letter made of parts follows its base already: what is typed is the difference.
    if let (Entered::Follow(_, extra, _), Some(_), Some(parts)) = (&entered, side, links::base(&base.font, base.data.as_deref(), weight, name, on))
        && *parts == *to.0
        && to.1 == on
    {
        return Taken::More(*extra);
    }
    if !can {
        count(Taken::Cannot)
    } else if !base.links.loops(name, side, to) {
        Taken::Link(key)
    } else if entered.is_bare() {
        Taken::Loops
    } else {
        count(Taken::Loops)
    }
}

/// What a sum such as `= (n + o) / 2` comes to at `weight`; a letter in it stands for its own `field`. `letter` gives the
/// glyph for a character or a name. `None` when a letter is not in the font or has no such value, or when it is no sum.
pub fn sum(font: &Font, weight: &Weight, field: Field, text: &str, letter: impl Fn(&str) -> Option<Arc<str>>) -> Option<f64> {
    let text = text.trim().replace(['\u{2212}', '–'], "-");
    let sum = Expr::parse(links::signs(&text).1).ok()?;
    let value = |name: &str| {
        let glyph = font.glyph(&letter(name)?)?;
        // Between two drawings it is made of theirs, as the letter is.
        let parts = links::drawings(font, weight, &glyph.name);
        parts.iter().try_fold(0.0_f64, |sum, (id, part)| Some(sum + part * glyph_metric(font, glyph, links::layer(glyph, id)?, field).ok()??))
    };
    let value = sum.eval(value).ok()?;
    (value.abs() <= MAX_COORDINATE).then(|| (value + 0.5).floor())
}

/// Why no change of the drawings gives a letter the number typed for it.
#[derive(Debug, PartialEq)]
pub enum Stop {
    Locked,
    /// This letter, which gives the typed one its room, has no drawing where one of the typed one stands.
    Lacks(Arc<str>),
}

/// What stands in the way of a change of the `sides` of `name` at `weight`.
pub fn stopped(base: &Base, kind: &Kind, weight: &Weight, name: &str, sides: &[Side]) -> Option<Stop> {
    let own = matches!(kind, Kind::Empty | Kind::Aligned(_));
    sides.iter().find_map(|side| {
        let to = if own { name.into() } else { target(&base.links, name, *side).0 };
        if base.font.glyph(&to).is_some_and(|glyph| glyph.info.locked) {
            return Some(Stop::Locked);
        }
        links::moved(&base.font, weight, name, &to).is_none().then_some(Stop::Lacks(to))
    })
}

/// Moves a side by `delta` units at `weight`: more room is positive.
pub fn shift(base: &Base, kind: &Kind, weight: &Weight, name: &str, side: Side, delta: f64, label: &str) -> CommandRef {
    let (to, side_of_to) = target(&base.links, name, side);
    match kind {
        Kind::Mono => {
            let mut edges = vec![(Arc::clone(&to), side_of_to)];
            edges.extend(base.links.following(&to, side_of_to));
            let mut steps = Vec::new();
            for (glyph, side) in edges {
                // More room on the left moves the drawing to the right.
                let command = if (side == Side::Left) == (delta >= 0.0) { "spacing.shiftOutlineRight" } else { "spacing.shiftOutlineLeft" };
                let own = links::moved(&base.font, weight, name, &glyph).filter(|_| glyph == to);
                for master in own.unwrap_or_else(|| links::sources(&base.font, weight, &glyph)) {
                    steps.push(json!({ "command": command, "params": { "glyphs": [&*glyph], "layer": master, "amount": delta.abs(), "keepComposites": true } }));
                }
            }
            batch(label, steps)
        }
        Kind::Empty => links::set_width(&base.font, &base.links, weight, name, delta, label),
        Kind::Aligned(_) => {
            let parts = links::shift_parts(&base.font, &base.links, weight, name, side, delta, label);
            parts.unwrap_or_else(|| links::shift(&base.font, &base.links, weight, name, side, delta, label))
        }
        _ => links::shift_as(&base.font, &base.links, weight, name, &to, side_of_to, delta, label),
    }
}
