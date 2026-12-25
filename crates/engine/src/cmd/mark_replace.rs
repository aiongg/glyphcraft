//! `glyph.addMark` with `replace`: a letter whose accent is only drawn gets the mark as a component in its place.
//!
//! The drawing is taken out in a copy of the font ([`without_accent`]), and the letter is then given the mark like any
//! other that lacks it ([`super::mark_decision`]). What is the accent is told by what is not: on every layer the letter
//! below has to be there, as a component or as paths that draw what a component of it would, within [`LIMIT`]. Closed paths
//! beside it, each on the side of the letter where the mark goes, are the accent. The mark has to draw something there in
//! its place, and one that goes across the letter replaces nothing, since it could be a part of the letter. Where that is
//! not so on one layer, or where the mark cannot be given afterwards, the letter keeps its drawing ([`give_in_place`]).
//!
//! What was beside the accent is compared once more in the font that follows ([`changed`]): replacing the accent changes the
//! accent and nothing else.

use glyphcraft_components::compose::{is_mark, path_to};
use glyphcraft_components::first_places::side_of;
use glyphcraft_components::propagate::{BaseRead, base_read};
use glyphcraft_geom::{BezPath, PathEl, Point, Rect, Shape as _};
use glyphcraft_hinting::Renumbered;
use glyphcraft_model::attach::{fit_layer, fitting_cost};
use glyphcraft_model::{Component, Font, Glyph, Layer, LayerSide, Shape};

use super::drawn_shape::farthest;
use super::holds::layer_name;
use super::make_component::{MEASURED, is_beside, is_locked};
use super::make_shape::CLOSE;
use super::mark_decision::{Given, give};
use super::mark_places::{Letter, Look, State};
use super::same_look::{self, compare, drawing, pieces};
use super::shape_places::{FIT_WORK, spend};
use super::shared::renumber_hints;
use crate::{EngineError, Result, work};

/// How far what stays may be from what was there.
const LIMIT: f64 = CLOSE + MEASURED;
/// Work units a run may take to compare the letters.
pub(super) const MAX_WORK: usize = 1_000_000_000;
/// How often the marks are given anew without the letters that have to keep their drawing.
const MAX_ROUNDS: usize = 8;

const MUCH: &str = "there are too many points to compare, on it or on the letters before it: name fewer letters at once";

type Told<T> = std::result::Result<T, String>;

/// A letter without its drawn accent.
pub(super) struct Plain<'l> {
    letter: &'l Letter,
    glyph: Glyph,
    /// The layers that had the drawing: the id of each, and what was on it beside the accent.
    beside: Vec<(String, Layer)>,
    hints: Renumbered,
}

/// `letter` with the letter below as a component and without its drawn accent, on each layer that has a drawing. `Err` says why
/// it has to keep that. `work`: see [`MAX_WORK`].
pub(super) fn without_accent<'l>(look: &Look, letter: &'l Letter, work: &mut usize) -> Told<Plain<'l>> {
    let font = look.font;
    let glyph = font.glyph(&letter.name).ok_or("the font does not have it")?;
    let base = letter.parts.first().ok_or("it is built of nothing")?;
    if path_to(font, base, &letter.name).is_some() {
        return Err(format!("`{base}` is built with it"));
    }
    let mut out = Plain { letter, glyph: Glyph::clone(glyph), beside: Vec::new(), hints: Renumbered::default() };
    for (layer, slot) in glyph.layers.iter().zip(&mut out.glyph.layers) {
        if !layer.is_source_layer() || look.state(letter, layer) != State::Drawn {
            continue;
        }
        let (plain, beside) =
            strip(look, letter, glyph, layer, &mut out.hints, work).map_err(|why| format!("{why} ({})", layer_name(font, layer)))?;
        *slot = plain;
        out.beside.push((layer.id.clone(), beside));
    }
    Ok(out)
}

/// Whether the letter below is drawn on `layer`, a layer of `letter`, rather than a component. `Err` where the layer is not made
/// of that letter, the other parts and paths.
fn has_drawn_letter(letter: &Letter, layer: &Layer) -> Told<bool> {
    const PARTS: &str = "it is built of other parts";
    let mut missing: Vec<(usize, &String)> = letter.parts.iter().enumerate().filter(|(i, _)| !letter.slots.contains(i)).collect();
    let mut has_paths = false;
    for (at, shape) in layer.shapes.iter().enumerate() {
        match shape {
            Shape::Path(_) if is_locked(layer, at) => return Err("a path or a node on it is locked".into()),
            Shape::Path(path) if !path.info.attrs.is_empty() => return Err("a path on it has a fill or a stroke of its own".into()),
            Shape::Path(_) => has_paths = true,
            Shape::Component(c) => {
                let part = missing.iter().position(|(_, part)| **part == c.glyph).ok_or(PARTS)?;
                missing.remove(part);
            }
            Shape::Image(_) | Shape::Raw(_) => return Err("it holds more than paths and components".into()),
        }
    }
    if !has_paths {
        return Err(PARTS.into());
    }
    match missing.iter().find(|(i, _)| *i > 0) {
        Some((_, other)) => Err(format!("`{other}` is drawn on it too")),
        None => Ok(!missing.is_empty()),
    }
}

/// The component on `layer` that the mark goes on where that is not the first part: the last letter before the mark, as in a
/// ligature.
fn last_letter<'s>(look: &Look, letter: &Letter, layer: &'s Layer) -> Option<&'s Shape> {
    let before = letter.parts.get(1..*letter.slots.first()?)?;
    let on = before.iter().rev().find(|part| !is_mark(look.font, look.data, part))?;
    layer.shapes.iter().rev().find(|s| matches!(s, Shape::Component(c) if c.glyph == *on))
}

/// A closed path as drawn.
struct Contour {
    bounds: Rect,
    /// Below zero where the path runs clockwise.
    area: f64,
    length: f64,
}

/// The closed paths of a drawing, without those that have no length.
fn contours(path: &BezPath) -> Vec<Contour> {
    let mut out = Vec::new();
    let mut one = BezPath::new();
    for element in path.elements() {
        if matches!(element, PathEl::MoveTo(_)) {
            one = BezPath::new();
        }
        one.push(*element);
        if matches!(element, PathEl::ClosePath) {
            out.push(Contour { bounds: one.bounding_box(), area: one.area(), length: one.perimeter(1.0) });
        }
    }
    out.retain(|c| c.length > 0.0);
    out
}

/// Whether two drawings that lie within [`LIMIT`] of each other fill the same: they have the same closed paths, each once, that run
/// the same way, or all of them the other way. `None` when `work` is spent.
fn fills_alike(a: &BezPath, b: &BezPath, work: &mut usize) -> Option<bool> {
    let (own, mut left) = (contours(a), contours(b));
    spend(work, own.len().saturating_mul(left.len()).saturating_add(1)).then_some(())?;
    if own.len() != left.len() {
        return Some(false);
    }
    let mut way: Option<bool> = None;
    for c in own {
        let may_differ = c.length * LIMIT;
        let is_it = |other: &Contour| {
            let (p, q) = (c.bounds, other.bounds);
            let sides = [p.x0 - q.x0, p.y0 - q.y0, p.x1 - q.x1, p.y1 - q.y1];
            sides.iter().all(|d| d.abs() <= LIMIT) && (c.area.abs() - other.area.abs()).abs() <= may_differ + 1.0
        };
        let Some(at) = left.iter().position(is_it) else { return Some(false) };
        let other = left.swap_remove(at);
        // A path thinner than the limit fills nothing to speak of.
        let same = (c.area > 0.0) == (other.area > 0.0);
        if c.area.abs() > may_differ && *way.get_or_insert(same) != same {
            return Some(false);
        }
    }
    Some(true)
}

/// `layer`, which has a drawn accent, as the letter below and the other parts alone, all as components, and what it drew beside
/// the accent.
fn strip(look: &Look, letter: &Letter, glyph: &Glyph, layer: &Layer, hints: &mut Renumbered, work: &mut usize) -> Told<(Layer, Layer)> {
    let font = look.font;
    let is_drawn = has_drawn_letter(letter, layer)?;
    let base = letter.parts.first().ok_or("it is built of nothing")?;
    let nothing = || format!("`{base}` has no drawing there");
    let seat = if is_drawn {
        let part = Component::new(base.as_str(), 0.0, 0.0);
        let read = font.glyph(base).and_then(|glyph| base_read(font, glyph, layer, &part));
        if !matches!(read, Some(BaseRead::Layer(_))) {
            return Err(nothing());
        }
        Shape::Component(part)
    } else {
        let is_base = |s: &&Shape| matches!(s, Shape::Component(c) if c.glyph == *base);
        layer.shapes.iter().find(is_base).cloned().ok_or_else(nothing)?
    };
    let with = |shapes: Vec<Shape>| {
        let mut out = layer.clone();
        out.info.hints = Vec::new();
        out.shapes = shapes;
        out
    };
    let below = drawing(font, glyph, &with(vec![seat.clone()]), work).ok_or(MUCH)?;
    let wanted = pieces(&below.outline);
    if !below.lost.is_empty() || wanted.is_empty() {
        return Err(nothing());
    }

    let mark = Shape::Component(Component::new(letter.form(), 0.0, 0.0));
    let new = drawing(font, glyph, &with(vec![mark]), work).ok_or(MUCH)?;
    if !new.lost.is_empty() || !contours(&new.outline).iter().any(|c| c.area.abs() > 0.0) {
        return Err(format!("`{}` draws nothing there, or not all of it can be drawn, to take the place of the drawn one", letter.form()));
    }

    // The paths as they are drawn, with the shapes that hang on them.
    let cost = fitting_cost(font, layer).saturating_mul(FIT_WORK).saturating_add(layer.shapes.len());
    if !spend(work, cost) {
        return Err(MUCH.into());
    }
    let fitted = fit_layer(font, layer).ok().flatten().map(|fit| fit.shapes);
    let shapes = fitted.as_ref().unwrap_or(&layer.shapes);
    let (mut beside, mut own, mut accent): (Vec<Shape>, BezPath, Vec<Point>) = (Vec::new(), BezPath::new(), Vec::new());
    for shape in shapes {
        let Shape::Path(path) = shape else {
            beside.push(shape.clone());
            continue;
        };
        let drawn = path.to_bez().map_err(|_| "a path on it is damaged")?;
        let its = pieces(&drawn);
        if is_drawn && farthest(&its, &wanted, |_| true, work).ok_or(MUCH)? <= LIMIT {
            own.extend(drawn);
            beside.push(shape.clone());
        } else if path.closed {
            accent.extend((!its.is_empty()).then(|| drawn.bounding_box().center()));
        } else {
            return Err("it has an open path that is no part of the letter".into());
        }
    }
    if is_drawn && (farthest(&wanted, &pieces(&own), |_| true, work).ok_or(MUCH)? > LIMIT || !fills_alike(&own, &below.outline, work).ok_or(MUCH)?) {
        return Err(format!("the letter on it is not drawn as `{base}` is"));
    }
    if !accent.is_empty() {
        let side = side_of(font, look.data, letter.form()).unwrap_or_default();
        let bounds = match last_letter(look, letter, layer) {
            Some(on) => drawing(font, glyph, &with(vec![on.clone()]), work).ok_or(MUCH)?.outline.bounding_box(),
            None => below.outline.bounding_box(),
        };
        let beside: Option<Vec<bool>> = accent.iter().map(|middle| is_beside(&side, *middle, bounds)).collect();
        let Some(beside) = beside else {
            return Err(format!(
                "it is not known beside which side of the letter `{}` goes, so a drawn one cannot be told from the letter",
                letter.form()
            ));
        };
        if beside.contains(&false) {
            return Err(format!("what is drawn beside the letter does not stand where `{}` goes", letter.form()));
        }
    }

    let mut plain = layer.clone();
    // The letter comes first in the recipe, and the other parts stand on it.
    plain.shapes = if is_drawn { vec![seat] } else { Vec::new() };
    let mut now: Vec<Option<usize>> = Vec::with_capacity(layer.shapes.len());
    for shape in &layer.shapes {
        let stays = matches!(shape, Shape::Component(_));
        now.push(stays.then_some(plain.shapes.len()));
        if stays {
            plain.shapes.push(shape.clone());
        }
    }
    if !layer.info.hints.is_empty() {
        // A reference past the old shapes pointed at nothing before and is left as it is.
        let map = |i: usize| now.get(i).map_or(Some(i), |at| *at);
        renumber_hints(layer, &mut plain, LayerSide::Foreground, &letter.name, &map, &mut hints.report);
        hints.insert(&letter.name, &layer.id, LayerSide::Foreground);
    }
    Ok((plain, with(beside)))
}

/// What became of the letters.
pub(super) struct Replaced {
    pub given: Given,
    /// The letters whose drawing gave way.
    pub names: Vec<String>,
    /// Those that keep it, and why.
    pub kept: Vec<(String, String)>,
    pub hints: Renumbered,
}

/// Gives the mark of `look` to those of `letters` that can have it. `plain` are those among them whose drawn accent gives way; one
/// that cannot be given the mark keeps it, and the others are given theirs in a font where it has it. Where [`give`] fails as a whole,
/// which does not say by which letter, all of `plain` keep it.
pub(super) fn give_in_place(look: &Look, letters: &[&Letter], mut plain: Vec<Plain>, budget: &mut usize) -> Result<Replaced> {
    let mut kept: Vec<(String, String)> = Vec::new();
    for round in 0..=MAX_ROUNDS {
        work::check()?;
        if round == MAX_ROUNDS {
            let why = "too many of the letters named with it have to keep their drawing: name fewer at once";
            kept.extend(plain.drain(..).map(|p| (p.letter.name.clone(), why.to_string())));
        }
        let mut start = look.font.clone();
        for p in &plain {
            *start.glyph_mut(&p.letter.name)? = p.glyph.clone();
        }
        let left: Vec<&Letter> = letters.iter().filter(|l| !kept.iter().any(|(name, _)| *name == l.name)).copied().collect();
        let given = match give(&look.on(&start), &left) {
            Ok(given) => given,
            // It may be one of these, and which one is not known.
            Err(EngineError::Disabled(_, why)) if !plain.is_empty() => {
                let why = why.trim_start_matches("nothing was changed, since ").to_string();
                kept.extend(plain.drain(..).map(|p| (p.letter.name.clone(), why.clone())));
                continue;
            }
            Err(e) => return Err(e),
        };
        let is_plain = |name: &str| plain.iter().any(|p| p.letter.name == name);
        let mut keep: Vec<(String, String)> = given.skipped.iter().filter(|(name, _)| is_plain(name)).cloned().collect();
        if keep.is_empty() && !plain.is_empty() {
            keep = changed(look, &given.font, &plain, budget)?;
        }
        if keep.is_empty() {
            let mut out = Replaced { given, names: Vec::new(), kept, hints: Renumbered::default() };
            for p in plain {
                out.names.push(p.letter.name.clone());
                out.hints.extend(p.hints);
            }
            return Ok(out);
        }
        plain.retain(|p| !keep.iter().any(|(name, _)| *name == p.letter.name));
        kept.extend(keep);
    }
    // The last round has no letter whose drawing could give way.
    Err(EngineError::Disabled("glyph.addMark".to_string(), "nothing was changed, since the letters could not be settled".to_string()))
}

/// The letters of `plain` that would not look in the font that follows from `given` as they did beside the accent, each with how.
fn changed(look: &Look, given: &Font, plain: &[Plain], work: &mut usize) -> Result<Vec<(String, String)>> {
    let failed =
        |e: glyphcraft_components::ComponentsError| EngineError::Disabled("glyph.addMark".to_string(), format!("nothing was changed, since {e}"));
    let result = crate::followed(look.font, given, look.data).map_err(failed)?;
    let mut out = Vec::new();
    for p in plain {
        let name = &p.letter.name;
        let (Some(was), Some(now)) = (look.font.glyph(name), result.glyph(name)) else { continue };
        let why = p.beside.iter().find_map(|(id, before)| {
            let mut after = now.layers.iter().find(|l| l.id == *id)?.clone();
            after.info.hints = Vec::new();
            after.shapes.retain(|s| !matches!(s, Shape::Component(c) if look.is_form(&c.glyph)));
            let why = match compare((look.font, was, before), (&result, now, &after), LIMIT, work) {
                same_look::Look::Same => return None,
                same_look::Look::Other(why) => why,
                same_look::Look::Unknown => MUCH.to_string(),
            };
            Some(format!("{why} ({})", layer_name(look.font, before)))
        });
        out.extend(why.map(|why| (name.clone(), why)));
    }
    Ok(out)
}
