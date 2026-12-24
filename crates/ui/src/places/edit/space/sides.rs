//! What a side of a letter can do, and the commands that move one. A side is the side on the paper, whichever way the
//! letter is read.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::{Font, Shape, param_flag};
use glyphcraft_spacing::derives_metrics;
use serde_json::{Value, json};

use crate::places::shared::line::Side;
use crate::places::shared::scripts::script_of;
use crate::places::shared::weights::Weight;
use crate::places::space::links::{self, Edge, Links};

/// As many drawn letters of one width make a font monospaced, when it does not say so itself.
const SAME_WIDTHS: usize = 26;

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
    Aligned(String),
    /// A character the font lacks.
    Missing,
}

impl Kind {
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
pub fn kind(font: &Font, weight: &Weight, name: &str, stands: bool, mono: bool) -> Kind {
    let Some(glyph) = font.glyph(name) else { return Kind::Missing };
    let Some(layer) = weight.sources().find_map(|master| glyph.layer(master)) else { return Kind::Missing };
    if !stands || layer.width <= 0.0 {
        Kind::Mark
    } else if derives_metrics(font, layer) {
        let base = layer.shapes.iter().find_map(|shape| match shape {
            Shape::Component(part) => Some(part.glyph.clone()),
            _ => None,
        });
        Kind::Aligned(base.unwrap_or_default())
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
    pub links: std::rc::Rc<Links>,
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
                for master in weight.sources() {
                    steps.push(json!({ "command": command, "params": { "glyphs": [&*glyph], "layer": master, "amount": delta.abs() } }));
                }
            }
            batch(label, steps)
        }
        Kind::Empty => {
            let glyph = base.font.glyph(name);
            let width = |master: &str| glyph.and_then(|g| g.layer(master)).map(|l| (l.width + delta).max(0.0));
            let step = |master: &str| {
                width(master).map(|value| json!({ "command": "spacing.setWidth", "params": { "glyphs": [name], "layer": master, "value": value } }))
            };
            batch(label, weight.sources().filter_map(step).collect())
        }
        _ => links::shift(&base.font, &base.links, weight, &to, side_of_to, delta, label),
    }
}
