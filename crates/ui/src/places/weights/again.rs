//! Beginning a drawing again from the other weights of its letter.
//!
//! Where the others reach the place of the drawing, the engine blends them. Past the last of several weights it carries them
//! on in a straight line, which the stems of a font seldom follow to its ends: there the drawing gets as much thicker or
//! thinner than that line as the letters that blend are, and their sides. The Bold of a font that has only a Regular
//! beside it would be a copy of the Regular, so it is made as thick as the Bold of the letters that blend, with sides
//! that change as theirs do. Where no letter says how the font changes there, or the drawing differs in more than its
//! weight, the copy is all there is: [`Again::Copy`], which is said before anything happens. The only drawing of a letter
//! is copied as it is, and nobody is asked: nothing is lost.

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::cmd::special_layers::{Begins, begins_from, keeps_its_parts};
use glyphcraft_engine::interp::instance::is_drawn;
use glyphcraft_engine::stem_width;
use glyphcraft_model::{Font, Glyph, Layer, Shape, axes};
use glyphcraft_spacing::derives_metrics_with;
use serde_json::{Value, json};

use super::add::LEVEL;
use super::axis::APART;
use super::edit::{batch, step};
use crate::places::edit::space::links::Links;
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::shared::order::Kind;
use crate::places::shared::store::Drawn;

/// The tag of the command that begins a drawing again.
pub(super) const AGAIN: &str = "again";
/// How many letters say how the font changes from one drawing to the other.
const SAMPLE: usize = 24;
/// The thickest a stroke gets or loses, as the engine takes it.
const MOST: f64 = 1000.0;

/// How a drawing begins again.
#[derive(Clone, Debug, PartialEq)]
pub enum Again {
    /// Blended from the others, or carried on from one of them as the font does: the steps.
    Follows(Vec<Value>),
    /// As a plain copy of this drawing, a layer id. `asks`: something is drawn there, which the copy takes the place of.
    Copy { of: String, steps: Vec<Value>, asks: bool },
    /// It cannot, and why.
    Not(Why),
}

/// Why a drawing cannot begin again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The letter has no other drawing.
    Alone,
    /// The other drawings do not blend with each other.
    Apart,
}

impl Again {
    pub fn command(&self, label: &str) -> Option<CommandRef> {
        match self {
            Again::Follows(steps) | Again::Copy { steps, .. } => Some(batch(label, steps.clone())),
            Again::Not(_) => None,
        }
    }
}

/// How much the letters of the font change from one drawing to another, or are other than a line through several, in units.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Change {
    stem: f64,
    left: f64,
    right: f64,
}

/// How the drawing `layer` of `glyph` begins again.
pub fn of(doc: &Doc, glyph: &Glyph, layer: &str) -> Again {
    let font = &*doc.font;
    let name = glyph.name.as_str();
    let mut steps = vec![step("layers.reInterpolate", json!({ "glyph": name, "layer": layer }))];
    let (parts, copied) = match begins_from(font, glyph, layer) {
        Begins::Copy(from) => (vec![(from.clone(), 1.0)], Some(from)),
        Begins::Beyond(parts) => (parts, None),
        Begins::Blend => return Again::Follows(steps),
        Begins::Nothing => return Again::Not(Why::Alone),
        Begins::Not => return Again::Not(Why::Apart),
    };
    let there = glyph.layers.iter().find(|l| l.id == layer);
    let as_it_is = |steps| match &copied {
        Some(from) => Again::Copy { of: from.clone(), steps, asks: there.is_some_and(|l| !l.shapes.is_empty()) },
        None => Again::Follows(steps),
    };
    let Some(own) = parts.first().and_then(|(id, _)| glyph.layer(id)) else { return as_it_is(steps) };
    if !parts.iter().all(|(id, _)| heavier_only(font, id, layer)) {
        return as_it_is(steps);
    }
    // Parts bring the weight of their own letters; only the room they stand in is the other drawing's.
    if !own.shapes.iter().any(|s| matches!(s, Shape::Path(_))) {
        if let Some(from) = &copied
            && (!derives_metrics_with(font, doc.data.as_deref(), glyph, own)
                || doc.data.as_deref().is_some_and(|data| keeps_its_parts(font, data, glyph, own)))
            && let Some(more) = first_part(own).and_then(|part| Some(font.glyph(part)?.layer(layer)?.width - font.glyph(part)?.layer(from)?.width))
        {
            steps.push(step("spacing.setWidth", json!({ "glyphs": [name], "layer": layer, "value": (own.width + more).max(0.0).round() })));
        }
        return Again::Follows(steps);
    }
    if !there.is_some_and(is_drawn) && glyph.layers.iter().filter(|l| l.is_master_layer() && is_drawn(l)).count() == 1 {
        return as_it_is(steps);
    }
    let Some(change) = change(doc, glyph, &parts, layer) else { return as_it_is(steps) };
    let amount = change.stem.round().clamp(-MOST, MOST);
    if amount != 0.0 {
        steps.push(step("filter.changeWeight", json!({ "glyph": name, "layer": layer, "amount": amount, "horizontal": (amount * LEVEL).round() })));
    }
    // A stroke grows by half on either side, into the room beside the letter.
    let sides = [("spacing.increaseLeftSidebearing", change.left), ("spacing.increaseRightSidebearing", change.right)];
    for (command, side) in sides {
        let more = (side + amount / 2.0).round();
        if more != 0.0 {
            steps.push(step(command, json!({ "glyphs": [name], "layer": layer, "amount": more, "keepComposites": true })));
        }
    }
    // A side that follows another letter follows it again.
    let links = Links::read_at(font, doc.data.as_deref(), Some(layer));
    if [Side::Left, Side::Right].iter().any(|side| links.of(name, *side).is_some()) {
        steps.push(step("glyph.updateMetrics", json!({ "glyphs": [name], "layer": layer, "keepComposites": true })));
    }
    Again::Follows(steps)
}

/// Whether the master `a` is bolder than `b`; `None` where they differ in something else, or not in their weight.
pub fn bolder(font: &Font, a: &str, b: &str) -> Option<bool> {
    let i = font.axes.iter().position(|axis| axis.tag == "wght").filter(|_| heavier_only(font, a, b))?;
    let weight = |id: &str| font.master(id).ok().map(|m| axes::mapping(font, i).to_user(m.location.design(&font.axes, i)));
    Some(weight(a)? > weight(b)?)
}

fn first_part(layer: &Layer) -> Option<&str> {
    layer.shapes.iter().find_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None })
}

/// Whether two masters differ in their weight and in nothing else.
fn heavier_only(font: &Font, a: &str, b: &str) -> bool {
    let (Ok(a), Ok(b)) = (font.master(a), font.master(b)) else { return false };
    let apart = |i: usize| (a.location.design(&font.axes, i) - b.location.design(&font.axes, i)).abs() >= APART;
    font.axes.iter().enumerate().all(|(i, axis)| apart(i) == (axis.tag == "wght"))
}

/// Whether two drawings blend as far as their paths go, and are made of nothing else.
fn alike(a: &Layer, b: &Layer) -> bool {
    let same = |(a, b): (&Shape, &Shape)| match (a, b) {
        (Shape::Path(a), Shape::Path(b)) => a.same_structure(b),
        _ => false,
    };
    !a.shapes.is_empty() && a.shapes.len() == b.shapes.len() && a.shapes.iter().zip(&b.shapes).all(same)
}

/// How the letters that blend change from the drawings `from`, taken together by their parts, to the drawing `to`: those of
/// the same kind as `glyph`, else any. `None` where none of them has a stroke to measure in both.
fn change(doc: &Doc, glyph: &Glyph, from: &[(String, f64)], to: &str) -> Option<Change> {
    let font = &*doc.font;
    let kind = |name: &str| doc.order.entry(name).map(|e| e.kind.plain());
    let own = kind(&glyph.name);
    // The box of `.notdef` is no letter, and no weight changes it.
    let letter = |g: &&Glyph| g.name != glyph.name && !g.name.starts_with('.');
    let blends = |g: &&Glyph| letter(g) && g.layer(to).is_some_and(|b| from.iter().all(|(id, _)| g.layer(id).is_some_and(|a| alike(a, b))));
    let all: Vec<&Glyph> = font.glyphs.iter().map(|g| &**g).filter(blends).filter(|g| kind(&g.name) != Some(Kind::Mark)).collect();
    let near: Vec<&Glyph> = all.iter().copied().filter(|g| kind(&g.name) == own).collect();
    measured(font, &near, from, to).or_else(|| measured(font, &all, from, to))
}

/// The middle change of some of `glyphs`, spread over all of them.
fn measured(font: &Font, glyphs: &[&Glyph], from: &[(String, f64)], to: &str) -> Option<Change> {
    let em = f64::from(font.units_per_em.max(1));
    let stem = |d: &Drawn| stem_width::usual(&d.outline, em).map(|(_, width)| width);
    let one = |g: &&Glyph| {
        let a: Vec<(Drawn, f64)> = from.iter().map(|(id, part)| (Drawn::of(font, g, id), *part)).collect();
        let b = Drawn::of(font, g, to);
        let was = |of: &dyn Fn(&Drawn) -> Option<f64>| a.iter().map(|(drawn, part)| Some(of(drawn)? * part)).sum::<Option<f64>>();
        Some(Change { stem: stem(&b)? - was(&stem)?, left: b.left() - was(&|d| Some(d.left()))?, right: b.right() - was(&|d| Some(d.right()))? })
    };
    let found: Vec<Change> = glyphs.iter().step_by(glyphs.len().div_ceil(SAMPLE).max(1)).filter_map(one).collect();
    let middle = |of: fn(&Change) -> f64| {
        let mut values: Vec<f64> = found.iter().map(of).filter(|v| v.is_finite()).collect();
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied()
    };
    Some(Change { stem: middle(|c| c.stem)?, left: middle(|c| c.left)?, right: middle(|c| c.right)? })
}
