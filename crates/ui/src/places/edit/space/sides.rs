//! What a side of a letter can do, and the commands that move one. A side is the side on the paper, whichever way the
//! letter is read.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_geom::expr::Expr;
use glyphcraft_model::{Font, MAX_COORDINATE, Shape, param_flag};
use glyphcraft_spacing::{Field, derives_metrics, glyph_metric, metrics_source};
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

/// `weight` with every drawing of the glyph `name` in it, so that a change goes to all of them. A drawing that has the
/// widths of another one goes with that one.
pub fn every(font: &Font, weight: &Weight, name: &str) -> Weight {
    let own = |id: &str| metrics_source(font, id).is_none_or(|from| from.id == id);
    let has = |id: &str| font.glyph(name).is_some_and(|glyph| glyph.layer(id).is_some());
    let blend = font.masters.iter().filter(|m| own(&m.id) && has(&m.id)).map(|m| (m.id.clone(), 1.0)).collect();
    Weight { blend, ..weight.clone() }
}

/// Moves the drawing inside its width, to the right by `delta` units: one side gets the room that the other one gives. The
/// letters that follow either side go along.
pub fn slide(base: &Base, kind: &Kind, weight: &Weight, name: &str, delta: f64, label: &str) -> CommandRef {
    let left = shift(base, kind, weight, name, Side::Left, delta, label);
    if *kind == Kind::Mono {
        return left;
    }
    let right = shift(base, kind, weight, name, Side::Right, -delta, label);
    let steps = |command: &CommandRef| command.params.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut all = steps(&left);
    all.extend(steps(&right));
    batch(label, all)
}

/// What a sum such as `= (n + o) / 2` comes to at `weight`; a letter in it stands for its own `field`. `letter` gives the
/// glyph for a character or a name. `None` when a letter is not in the font or has no such value, or when it is no sum.
pub fn sum(font: &Font, weight: &Weight, field: Field, text: &str, letter: impl Fn(&str) -> Option<Arc<str>>) -> Option<f64> {
    let text = text.trim().replace(['\u{2212}', '–'], "-");
    let sum = Expr::parse(text.strip_prefix('=').unwrap_or(&text)).ok()?;
    let value = |name: &str| {
        let glyph = font.glyph(&letter(name)?)?;
        // Between two drawings it is made of theirs, as the letter is.
        let mut parts = weight.blend.iter().filter(|(_, part)| part.abs() > 1e-4);
        parts.try_fold(0.0_f64, |sum, (master, part)| Some(sum + part * glyph_metric(font, glyph, glyph.layer(master)?, field).ok()??))
    };
    let value = sum.eval(value).ok()?;
    (value.abs() <= MAX_COORDINATE).then(|| (value + 0.5).floor())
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
                    steps.push(json!({ "command": command, "params": { "glyphs": [&*glyph], "layer": master, "amount": delta.abs(), "keepComposites": true } }));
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
        Kind::Aligned(_) => {
            let parts = links::shift_parts(&base.font, &base.links, weight, name, side, delta, label);
            parts.unwrap_or_else(|| links::shift(&base.font, &base.links, weight, name, side, delta, label))
        }
        _ => links::shift(&base.font, &base.links, weight, &to, side_of_to, delta, label),
    }
}
