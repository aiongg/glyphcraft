//! Whether a layer draws after an edit what it drew before it. The caller asks this of the font as it is once the command has
//! ended ([`crate::followed`]): the parts that got their first drawing have their anchors, and what is aligned stands where
//! alignment puts it.
//!
//! - What cannot be drawn (a component of a glyph that the font lacks or that contains itself, a damaged path) is compared by
//!   what it is and where it stands. The rest of the layer is compared as drawn.
//! - What was not seen is never the same: past a limit the answer is [`Look::Unknown`].

use glyphcraft_components::MAX_COMPONENT_DEPTH;
use glyphcraft_components::propagate::{BaseRead, base_read};
use glyphcraft_geom::{Affine, BezPath, PathSeg, Piece};
use glyphcraft_model::attach::{fit_layer, fitting_cost};
use glyphcraft_model::{Font, Glyph, Layer, MAX_OUTLINE_ELEMENTS, ModelError, Path, Shape};

use super::drawn_shape::Compared;
use super::shape_places::{FIT_WORK, spend};

/// How far the numbers that turn and scale what cannot be drawn may differ.
const TURNED: f64 = 1e-6;

/// How a layer compares with what it was.
#[derive(Debug, PartialEq)]
pub(super) enum Look {
    /// Within the limit.
    Same,
    /// Why it looks different.
    Other(String),
    /// It could not be compared: the work is spent, or the layer draws too much.
    Unknown,
}

/// Whether the layer `id` of `glyph` draws in `new` what it draws in `old`, with the same width, each within `limit` units.
pub(super) fn look(old: &Font, new: &Font, glyph: &str, id: &str, limit: f64, work: &mut usize) -> Look {
    let Some((was_in, was)) = find(old, glyph, id) else { return Look::Unknown };
    let Some((now_in, now)) = find(new, glyph, id) else { return Look::Other("the layer would be gone".into()) };
    if !near(was.width, now.width, limit) {
        return Look::Other(format!("the width would change from {:.1} to {:.1}", was.width, now.width));
    }
    compare((old, was_in, was), (new, now_in, now), limit, work)
}

/// Whether a layer of a glyph draws within `limit` units what another one does, each in its font. The widths are not compared.
pub(super) fn compare(was: (&Font, &Glyph, &Layer), now: (&Font, &Glyph, &Layer), limit: f64, work: &mut usize) -> Look {
    let Some(before) = drawing(was.0, was.1, was.2, work) else { return Look::Unknown };
    let Some(after) = drawing(now.0, now.1, now.2, work) else { return Look::Unknown };
    match same_lost(&before.lost, after.lost, limit, work) {
        None => return Look::Unknown,
        Some(false) => return Look::Other("a part that cannot be drawn would stand elsewhere".into()),
        Some(true) => {}
    }
    match Compared::between(pieces(&before.outline), pieces(&after.outline), work).and_then(|c| c.off(work)) {
        Some(off) if off <= limit => Look::Same,
        Some(off) => Look::Other(format!("the outline would come out {off:.1} units different")),
        None => Look::Unknown,
    }
}

fn find<'f>(font: &'f Font, glyph: &str, id: &str) -> Option<(&'f Glyph, &'f Layer)> {
    let glyph: &Glyph = font.glyph(glyph)?;
    Some((glyph, glyph.layers.iter().find(|l| l.id == id)?))
}

pub(super) fn pieces(path: &BezPath) -> Vec<Piece> {
    let piece = |s| match s {
        PathSeg::Line(l) => Piece::Line(l),
        PathSeg::Quad(q) => Piece::Quad(q),
        PathSeg::Cubic(c) => Piece::Cubic(c),
    };
    path.segments().map(piece).collect()
}

/// Whether two numbers are within `limit`, or the same one that is no number.
fn near(a: f64, b: f64, limit: f64) -> bool {
    a == b || (a.is_nan() && b.is_nan()) || (a - b).abs() <= limit
}

/// Something that cannot be drawn.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Thing {
    /// A component of this glyph.
    Glyph(String),
    /// A path, by the bits of its nodes as the outline has them.
    Path(Vec<(u64, u64)>),
}

/// Something that cannot be drawn, and where it stands on the layer.
pub(super) type Lost = (Thing, Affine);

/// Whether the two lists hold the same things at the same places, in whatever order. `None` when `work` is spent.
fn same_lost(before: &[Lost], mut after: Vec<Lost>, limit: f64, work: &mut usize) -> Option<bool> {
    let size = |(thing, _): &Lost| if let Thing::Path(nodes) = thing { nodes.len().saturating_add(1) } else { 1 };
    let all = after.iter().map(size).fold(1usize, usize::saturating_add);
    spend(work, before.len().saturating_mul(all).saturating_add(1)).then_some(())?;
    let stands = |a: &Affine, b: &Affine| {
        let limits = [TURNED, TURNED, TURNED, TURNED, limit, limit];
        a.as_coeffs().into_iter().zip(b.as_coeffs()).zip(limits).all(|((a, b), limit)| near(a, b, limit))
    };
    for (thing, place) in before {
        let Some(at) = after.iter().position(|(other, there)| other == thing && stands(place, there)) else { return Some(false) };
        after.swap_remove(at);
    }
    Some(after.is_empty())
}

/// What a layer draws, and what of it cannot be drawn.
pub(super) struct Drawing {
    pub outline: BezPath,
    pub lost: Vec<Lost>,
}

/// What `layer` of `glyph` draws. On an intermediate layer a component shows its glyph's layer at that place, where it has one;
/// [`Font::layer_outline_of`] reads the master's. `None` when `work` is spent, which is then 0, and when the layer draws, or
/// loses, more than [`MAX_OUTLINE_ELEMENTS`].
pub(super) fn drawing(font: &Font, glyph: &Glyph, layer: &Layer, work: &mut usize) -> Option<Drawing> {
    let mut drawer =
        Drawer { font, out: Drawing { outline: BezPath::new(), lost: Vec::new() }, room: MAX_OUTLINE_ELEMENTS, work, within: Vec::new() };
    if layer.is_master_layer() {
        match font.layer_outline_of(glyph, layer) {
            Ok(outline) => {
                drawer.put(outline)?;
                return Some(drawer.out);
            }
            Err(ModelError::OutlineTooLarge(_)) => return None,
            // Shape by shape, for what of it can be drawn.
            Err(_) => {}
        }
    }
    drawer.add(layer, Affine::IDENTITY)?;
    Some(drawer.out)
}

struct Drawer<'a> {
    font: &'a Font,
    out: Drawing,
    /// How much more the drawing may get, over all components: elements of the outline, things that are lost and their nodes.
    room: usize,
    work: &'a mut usize,
    /// The layers that are being drawn, each within the one before it.
    within: Vec<&'a Layer>,
}

impl<'a> Drawer<'a> {
    fn take(&mut self, size: usize) -> Option<()> {
        self.room = self.room.checked_sub(size)?;
        spend(self.work, size.saturating_add(1)).then_some(())
    }

    fn lose(&mut self, glyph: &str, place: Affine) -> Option<()> {
        self.take(1)?;
        self.out.lost.push((Thing::Glyph(glyph.to_string()), place));
        Some(())
    }

    fn put(&mut self, path: BezPath) -> Option<()> {
        self.take(path.elements().len())?;
        self.out.outline.extend(path);
        Some(())
    }

    fn add(&mut self, layer: &'a Layer, place: Affine) -> Option<()> {
        let font = self.font;
        let cost = fitting_cost(font, layer).saturating_mul(FIT_WORK).saturating_add(layer.shapes.len()).saturating_add(1);
        spend(self.work, cost).then_some(())?;
        self.within.push(layer);
        // As the outline of a master leaves out what cannot be fitted.
        let fitted = fit_layer(font, layer).ok().flatten().map(|fit| fit.shapes);
        for shape in fitted.as_ref().unwrap_or(&layer.shapes) {
            match shape {
                Shape::Path(path) => match path.to_bez() {
                    Ok(drawn) => self.put(place * drawn)?,
                    Err(_) => {
                        self.take(path.nodes.len().saturating_add(1))?;
                        self.out.lost.push((Thing::Path(bits(path)), place));
                    }
                },
                Shape::Component(c) => {
                    let stands = place * c.affine();
                    let Some(base) = font.glyph(&c.glyph) else {
                        self.lose(&c.glyph, stands)?;
                        continue;
                    };
                    let read = match base_read(font, base, layer, c) {
                        Some(BaseRead::Layer(read)) if base.info.parts.is_empty() => Some(read),
                        _ => None,
                    };
                    if read.is_none_or(Layer::is_master_layer) {
                        let (drawn, cost) = font.component_outline_counted(c, &layer.master);
                        spend(self.work, cost.saturating_add(1)).then_some(())?;
                        match drawn {
                            Ok(drawn) => {
                                self.put(place * drawn)?;
                                continue;
                            }
                            Err(ModelError::OutlineTooLarge(_)) => return None,
                            Err(_) => {}
                        }
                    }
                    match read {
                        Some(read) if self.within.len() <= MAX_COMPONENT_DEPTH && !self.within.iter().any(|l| std::ptr::eq(*l, read)) => {
                            self.add(read, stands)?;
                        }
                        _ => self.lose(&c.glyph, stands)?,
                    }
                }
                Shape::Image(_) | Shape::Raw(_) => {}
            }
        }
        self.within.pop();
        Some(())
    }
}

fn bits(path: &Path) -> Vec<(u64, u64)> {
    path.resolved().nodes.iter().map(|n| (n.x.to_bits(), n.y.to_bits())).collect()
}

#[cfg(test)]
#[path = "same_look_tests.rs"]
mod tests;
