//! Composites whose components overlap, in a static TrueType font (`compile.overlappingComponents`,
//! `docs/spec/40-compile.md` § 3.8).
//!
//! Remove Overlap joins them: a composite two of whose components share area becomes contours, one
//! outline without overlaps. The specification of `glyf` asks a static font either for that or for
//! the flag `OVERLAP_COMPOUND`, since a renderer may leave a seam or a hole where two components
//! overlap. So a composite that keeps overlapping components has the flag: with *Keep Overlapping
//! Components* on or Remove Overlap off, where the composite must stay one ([`held`]), and where the
//! components cannot be tested or joined.
//!
//! Each component counts as drawn in full. A nested composite that overlaps in itself is joined as
//! a glyph of its own, and the glyphs that use it stay composites. Components that only touch do
//! not overlap.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use glyphcraft_geom::{BezPath, Point, Rect, Shape};
use glyphcraft_model::{Font, MAX_COMPONENT_DEPTH, Resolved, ResolvedGlyph, param_flag};
use glyphcraft_pathops::{intersection, run_with_time_limit};

use crate::components_opt::SplitGlyphs;
use crate::outline::{Flavour, Prepared, decomposed, has_open_contour, merged, points};
use crate::preflight::transformed;
use crate::{CompileError, Expansion, Options};

/// The yes-or-no parameter that keeps overlapping components as components.
pub const KEEP_OVERLAPPING_COMPONENTS: &str = "Keep Overlapping Components";
/// Two components overlap when they share more than this, in square font units. Edges that touch
/// share less, whatever the rounding of the shared outline.
const SHARED_AREA: f64 = 1.0;
/// Most components whose boxes are compared with each other; a composite with more goes to the
/// test of the outlines.
const MAX_COMPARED_BOXES: usize = 64;
/// Most path elements, each use of a component counted as one more, that the components of a
/// composite may draw for the test. The intersections and the union compare edges in pairs, and a
/// worker that runs out of time cannot be stopped, so the size has to bound the work.
const MAX_COMPOSITE_ELEMENTS: usize = 10_000;
/// Most path elements the test of one composite hands to the intersections, over all of them.
const MAX_TESTED_ELEMENTS: usize = 200_000;

/// What a build does with a composite whose components overlap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlappingComponents {
    /// It becomes one outline; one that has to stay a composite is marked.
    Join,
    /// It stays a composite, marked with `OVERLAP_COMPOUND`.
    Mark,
    /// It stays a composite and nothing is tested: `CFF ` has no composites, a variable font marks
    /// every composite, and the reference compilers write static fonts this way
    /// ([`crate::components_opt::ComponentOptions::leave_overlapping`]).
    #[default]
    Leave,
}

impl OverlappingComponents {
    /// What the static font of `resolved` does.
    pub(crate) fn of(resolved: &Resolved, flavour: Flavour, options: &Options) -> Self {
        if flavour == Flavour::Cff || options.components.leave_overlapping {
            return Self::Leave;
        }
        let keep = resolved.params.get(KEEP_OVERLAPPING_COMPONENTS).and_then(param_flag).unwrap_or(false);
        if options.remove_overlap && !keep { Self::Join } else { Self::Mark }
    }
}

/// The composites among `glyphs` that stay composites whatever their components do: those written
/// with a TrueType program of their own, which numbers the components, and those the contours of a
/// mixed glyph were split from, which would leave the split glyph unused.
pub(crate) fn held(source: &Font, resolved: &Resolved, glyphs: &[ResolvedGlyph], options: &Options) -> HashSet<String> {
    let mut out = crate::tt_hints::composites_with_own_programs(source, resolved, glyphs, options);
    if options.components.split_mixed {
        let split = SplitGlyphs::of(source, glyphs);
        out.extend(glyphs.iter().filter(|g| g.components.last().is_some_and(|c| split.contains(&c.base))).map(|g| g.name.clone()));
    }
    out
}

/// What a glyph draws with its components, found without drawing it.
#[derive(Clone, Copy)]
struct Extent {
    /// Its path elements and uses of components; `usize::MAX` for more than can be counted.
    size: usize,
    /// A box round its points: the box of a nested component is turned as a box, so this may be
    /// larger than the drawing. `None` for a glyph without points.
    rect: Option<Rect>,
}

/// Draws the components of composites. Memo and budget are its own, so that no font is refused for
/// the sake of the test.
pub(crate) struct Components<'a> {
    glyphs: &'a [ResolvedGlyph],
    index: &'a HashMap<&'a str, usize>,
    decompose: &'a [bool],
    memo: HashMap<usize, Vec<BezPath>>,
    extents: HashMap<usize, Extent>,
    expansion: Expansion,
    /// The budget did not suffice for a glyph; none is drawn from then on.
    spent: bool,
}

impl<'a> Components<'a> {
    pub(crate) fn new(glyphs: &'a [ResolvedGlyph], index: &'a HashMap<&'a str, usize>, decompose: &'a [bool], limit: usize) -> Self {
        Self { glyphs, index, decompose, memo: HashMap::new(), extents: HashMap::new(), expansion: Expansion::new(limit), spent: false }
    }

    /// Whether two components of `g` are close enough to overlap, by their boxes; they are then
    /// ready for [`Self::drawn`]. `None`: they are, or may be, but are too large to be drawn.
    pub(crate) fn meet(&mut self, g: &ResolvedGlyph) -> Option<bool> {
        if g.components.len() < 2 {
            return Some(false);
        }
        let mut boxes: Vec<Rect> = Vec::new();
        let (mut close, mut size) = (false, 0usize);
        for c in &g.components {
            let Some(&j) = self.index.get(c.base.as_str()) else { continue };
            let extent = self.extent(j, 0);
            size = size.saturating_add(extent.size).saturating_add(1);
            let Some(rect) = extent.rect else { continue };
            let rect = c.transform.transform_rect_bbox(rect);
            close = close || boxes.len() >= MAX_COMPARED_BOXES || boxes.iter().any(|b| share(b, &rect));
            boxes.push(rect);
        }
        if size == usize::MAX {
            return None;
        }
        if !close {
            return Some(false);
        }
        if size > MAX_COMPOSITE_ELEMENTS || self.spent {
            return None;
        }
        self.spent = self.draw(g, size).is_err();
        (!self.spent).then_some(true)
    }

    /// Draws the bases of `g`, which draws `size` elements with them.
    fn draw(&mut self, g: &ResolvedGlyph, size: usize) -> Result<(), CompileError> {
        for c in &g.components {
            if let Some(&j) = self.index.get(c.base.as_str())
                && !self.memo.contains_key(&j)
            {
                decomposed(self.glyphs, self.index, self.decompose, j, 0, &mut self.memo, &mut self.expansion)?;
            }
        }
        // `drawn` makes as many again.
        self.expansion.take(size, &g.name)
    }

    fn extent(&mut self, j: usize, depth: usize) -> Extent {
        if let Some(known) = self.extents.get(&j) {
            return *known;
        }
        let endless = Extent { size: usize::MAX, rect: None };
        let Some(g) = self.glyphs.get(j).filter(|_| depth <= MAX_COMPONENT_DEPTH) else { return endless };
        // What a glyph that reaches itself finds.
        self.extents.insert(j, endless);
        let mut extent = Extent { size: g.contours.iter().map(|c| c.elements().len()).sum(), rect: bounds(&g.contours) };
        for c in &g.components {
            let Some(&k) = self.index.get(c.base.as_str()) else { continue };
            let part = self.extent(k, depth + 1);
            extent.size = extent.size.saturating_add(part.size).saturating_add(1);
            let rect = part.rect.map(|r| c.transform.transform_rect_bbox(r));
            extent.rect = match (extent.rect, rect) {
                (Some(a), Some(b)) => Some(a.union(b)),
                (a, b) => a.or(b),
            };
        }
        self.extents.insert(j, extent);
        extent
    }

    /// The contours of each component of `g`, which [`Self::meet`] was asked about.
    pub(crate) fn drawn(&self, g: &ResolvedGlyph) -> Vec<Vec<BezPath>> {
        g.components
            .iter()
            .map(|c| {
                let base = self.index.get(c.base.as_str()).and_then(|j| self.memo.get(j));
                base.into_iter().flatten().map(|p| transformed(p, c.transform, c.reversed)).collect()
            })
            .collect()
    }
}

/// The box round every point of `contours`, control points included.
fn bounds(contours: &[BezPath]) -> Option<Rect> {
    let mut all = contours.iter().flat_map(points);
    let first: Point = all.next()?;
    Some(all.fold(Rect::from_points(first, first), |b, p| b.union_pt(p)))
}

/// Can what is in `a` and what is in `b` share more than [`SHARED_AREA`]?
fn share(a: &Rect, b: &Rect) -> bool {
    let width = a.x1.min(b.x1) - a.x0.max(b.x0);
    let height = a.y1.min(b.y1) - a.y0.max(b.y0);
    width > 0.0 && height > 0.0 && width * height > SHARED_AREA
}

/// What came of the components of one glyph.
#[derive(Debug, PartialEq)]
pub(crate) enum Settled {
    /// No two of them overlap.
    Apart,
    /// Two of them overlap, and they were to stay components.
    Overlapping,
    /// Two of them overlapped: the outline of all of them together, and how many open paths it
    /// leaves out.
    Joined { contours: Vec<BezPath>, open: usize },
}

/// Tests whether two of `parts`, the contours of a glyph's components, overlap, and with `join`
/// makes one outline of them when they do. With `drop_open` open paths take no part; without it
/// they count as closed, as a TrueType outline has them. An error says why it could not be done
/// within `limit`.
pub(crate) fn settle(mut parts: Vec<Vec<BezPath>>, limit: Duration, join: bool, drop_open: bool) -> Result<Settled, String> {
    let job = move || -> Result<Settled, String> {
        let mut open = 0usize;
        for part in &mut parts {
            if drop_open {
                part.retain(|c| {
                    let is_open = has_open_contour(c);
                    // A stray node is no path.
                    open += usize::from(is_open && c.elements().len() > 1);
                    !is_open
                });
            } else {
                part.iter_mut().filter(|c| has_open_contour(c)).for_each(BezPath::close_path);
            }
        }
        if !overlap(&parts)? {
            return Ok(Settled::Apart);
        }
        if !join {
            return Ok(Settled::Overlapping);
        }
        let all: Vec<BezPath> = parts.into_iter().flatten().collect();
        let (contours, _) = merged(&all).map_err(|e| e.to_string())?;
        Ok(Settled::Joined { contours, open })
    };
    run_with_time_limit(limit, job).map_err(|e| e.to_string())?
}

/// Do two of `parts` share more than [`SHARED_AREA`]?
fn overlap(parts: &[Vec<BezPath>]) -> Result<bool, String> {
    let boxes: Vec<Option<Rect>> = parts.iter().map(|p| bounds(p)).collect();
    let mut left = MAX_TESTED_ELEMENTS;
    for (k, (part, here)) in parts.iter().zip(&boxes).enumerate() {
        let Some(here) = here else { continue };
        let near: Vec<&BezPath> =
            parts.iter().zip(&boxes).take(k).filter(|(_, b)| b.as_ref().is_some_and(|b| share(b, here))).flat_map(|(p, _)| p).collect();
        if near.is_empty() {
            continue;
        }
        let elements: usize = near.iter().copied().chain(part).map(|c| c.elements().len()).sum();
        left = left.checked_sub(elements).ok_or("too many components lie over each other")?;
        // The parts before this one do not overlap each other, or the loop had ended, so taking
        // them together cancels nothing.
        let near: Vec<BezPath> = near.into_iter().cloned().collect();
        let shared: f64 = intersection(&near, part).map_err(|e| e.to_string())?.iter().map(Shape::area).sum();
        if shared.abs() > SHARED_AREA {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `outline` with the mark, when it is a composite.
pub(crate) fn marked(outline: &Prepared) -> Prepared {
    match outline {
        Prepared::Composite { components, .. } => Prepared::Composite { components: components.clone(), overlaps: true },
        other => other.clone(),
    }
}

/// Marks every composite of `glyphs` that reaches a marked one through its components: its drawing
/// holds that glyph's overlap.
pub(crate) fn mark_users(glyphs: &[ResolvedGlyph], index: &HashMap<&str, usize>, outlines: &mut [Prepared]) {
    let marked = |o: &Prepared| matches!(o, Prepared::Composite { overlaps: true, .. });
    let start: Vec<usize> = outlines.iter().enumerate().filter(|(_, o)| marked(o)).map(|(i, _)| i).collect();
    each_user(glyphs, index, start, |i| match outlines.get_mut(i) {
        Some(Prepared::Composite { overlaps, .. }) => !std::mem::replace(overlaps, true),
        _ => false,
    });
}

/// Calls `visit` with every glyph that has one of `queue` as a component, and goes on to the
/// users of each for which it returns true, which it may do once for a glyph.
pub(crate) fn each_user(glyphs: &[ResolvedGlyph], index: &HashMap<&str, usize>, mut queue: Vec<usize>, mut visit: impl FnMut(usize) -> bool) {
    if queue.is_empty() {
        return;
    }
    let mut users: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, g) in glyphs.iter().enumerate() {
        for c in &g.components {
            if let Some(&j) = index.get(c.base.as_str()) {
                users.entry(j).or_default().push(i);
            }
        }
    }
    while let Some(j) = queue.pop() {
        for &i in users.get(&j).into_iter().flatten() {
            if visit(i) {
                queue.push(i);
            }
        }
    }
}

#[cfg(test)]
#[path = "overlapping_tests.rs"]
mod tests;
