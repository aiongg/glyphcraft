//! Automatic alignment (M6.2): which components of a layer are placed automatically, and where.
//!
//! Rows: `components.autoAlign*`, `components.pathOnLayerDisablesAutoAlign`,
//! `components.underscoreAnchorSnapsToPlainAnchor`, `components.autoAlignBaseThenMarks`,
//! `components.marksStackInOrder`, `components.alternativeAnchorSuffix`,
//! `components.multipleBasesSetSideBySide`, `components.marksBelongToPrecedingBase`,
//! `components.exitEntryAnchorsConnectBases`, `components.singleNumberComponentShiftsVertically`,
//! `components.fontWideDisableAutoAlign`, `fontInfo.disableAutomaticAlignment`.
//!
//! Contract (`docs/plans/M6.md` § 3 › Design decisions):
//! - A component is aligned when the font's Disable Automatic Alignment setting is off and its
//!   stored alignment is `Forced`, or `Default` on a layer that holds only components;
//!   `Horizontal` aligns it horizontally only; `Disabled` never. The only component of a layer
//!   behaves as `Horizontal`.
//! - `Default` sets letters and numbers in their place. A component of any other category that no anchor holds
//!   and none joins is *let go*: it counts as placed by hand ([`Kind`]). On an automatic layer
//!   ([`crate::auto_layer`]) `Default` places every category, as `Forced` does.
//! - Aligned positions are stored in the font. [`align_layer`] computes them and returns the
//!   layer with the new transforms and width written; it reads the targets from
//!   [`crate::propagate`]. The engine runs it through [`crate::metrics::realign`] after every
//!   font-changing command; opening a file does not align.
//! - Placement only moves components: scale, rotation, flip and slant are kept.
//! - Pure functions; a failure changes nothing.
//!
//! How a layer is laid out, component by component in shape order:
//! - A component is a *mark* when one of its underscore anchors (`_top`) finds its plain
//!   counterpart (`top`) among the anchors of the current *cluster*: the nearest base before it
//!   and the marks attached since. Its underscore anchor is put on that anchor. Its own plain
//!   anchors then replace those of the same name in the cluster, so marks stack. The component's
//!   `anchor` attribute picks an alternative target (`top_viet`), or the base of a ligature
//!   (`top_2`); a name that no longer exists falls back to the plain one.
//! - On a layer with paths the drawing is the base that stands first: the layer's own anchors hold
//!   the marks that find no counterpart among the components before them. It takes no part in the
//!   width and in chains.
//! - Every other component is a *base* and starts a new cluster. The first base sits at x = 0;
//!   each later one follows the advance of the bases before it, or, when the previous cluster has
//!   a `#exit` anchor and this base has `#entry`, is put so the two coincide. A base flipped
//!   horizontally is shifted by its advance so it stays inside its box. A base keeps its stored
//!   vertical position when it is flipped vertically, and sits on y = 0 otherwise.
//! - Bases joined by `#exit` and `#entry` are one *chain*. One that joins towards the left (a
//!   right-to-left ligature) is moved right, with its marks, until its leftmost advance box starts
//!   where the bases before the chain end. The next base follows the chain's rightmost box.
//! - Anchors are read with the component's flips applied: a vertical flip swaps names containing
//!   `top` and `bottom`, a horizontal one `left`/`right` and `entry`/`exit`.
//! - Components that are not aligned keep their stored transform; their anchors serve later marks and
//!   the bases joined to them.
//! - The bases set side by side from the left edge are the *row* ([`glyphcraft_model::aligned_row`]).
//!   A base that is not aligned or is let go ends it and adds nothing to it: a later base stays where it is,
//!   unless it is joined to the one before it. On a layer with such a component, a base whose
//!   alignment is `Default` is not set in the row either, only a `Forced` or `Horizontal` one.
//! - Alignment reads no kerning. A gap that a row has between two bases, as the kerning of the app that saved the file, stays when a
//!   base is edited: [`align_layer_after`] takes it from the font before the edit. [`align_layer`] knows no such font and
//!   sets the bases at the sum of their advances.
//! - A component that is all there is on its layer keeps its height, and stands to the right by what the italic
//!   angle makes of that height, rounded to the grid. The width does not include it. One whose alignment is
//!   `Horizontal` stands at x = 0 at any height. A number whose glyph has a width of its own ([`has_own_metrics`]) is
//!   let go.
//! - A pixel of the Pixel tool ([`is_painted_pixel`]) takes no part. It is drawing on top of the
//!   letters: it moves no pen, holds no mark, and the others are aligned as if it were not there.
//! - The width is the end of the row, plus the `=+N` / `=-N` offsets of the layer's
//!   metrics keys (the left offset also shifts the row). It is written only on layers without paths
//!   whose first base is in the row: any other width is the designer's. Forced components on a layer
//!   with paths are placed, and the width stays.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{Point, grid_step, round_to_grid};
use glyphcraft_glyphdata::{Category, GlyphData};
pub use glyphcraft_model::aligned_row::{PIXEL_GLYPH, ROUND_PIXEL_GLYPH, is_painted_pixel, is_pixel_glyph};
use glyphcraft_model::aligned_row::{has_part_by_hand, joins_row};
use glyphcraft_model::shown_metrics::glyph_italic_angle;
use glyphcraft_model::smart::{anchor_interpolation_cost, component_width};
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, MAX_COORDINATE, Shape, Transform};

use crate::auto_layer::layer_recipe;
use crate::compose::category_of;
use crate::metrics::Renamed;
use crate::propagate::{AnchorCache, AnchorSource, BaseRead, EffectiveAnchor, base_layer, base_read, located_base};
use crate::{ComponentsError, MAX_ALIGN_WORK, MAX_COMPONENT_DEPTH, MAX_LAYER_COMPONENTS};

/// Most anchor targets kept while one layer is aligned, over all its clusters together.
pub(crate) const MAX_ALIGN_TARGETS: usize = 65_536;

/// A computed position this close to the stored one keeps the stored value, so float noise never
/// counts as a change.
const SAME: f64 = 1e-6;

/// Two bases less than this far from where their advances have them stand there: the difference comes from rounding.
const ROUNDING: f64 = 0.5;

/// How far two bases may stand from where scaling with their letters brings them: the places and the advance are rounded each on its own.
const SCALED: f64 = 2.0;

/// How a component is placed automatically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignMode {
    /// Both directions.
    Full,
    /// Horizontally only; the vertical position is the designer's.
    Horizontal,
}

/// The automatic placement of one component.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// Index into `Layer::shapes`.
    pub shape: usize,
    pub mode: AlignMode,
    /// The component's transform with the aligned position.
    pub transform: Transform,
}

/// How the component at shape index `shape` of `layer` is aligned ([`aligned_components`]); `None` when it is not
/// aligned or `shape` is not a component. For all of a layer ask [`aligned_components`] once.
pub fn component_alignment(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer, shape: usize) -> Option<AlignMode> {
    if alignment_off(font) {
        return None;
    }
    let Some(Shape::Component(c)) = layer.shapes.get(shape) else { return None };
    let facts = LayerFacts::of(layer);
    mode_of(&facts, c).filter(|_| !released(font, glyph, layer, &facts, &mut AnchorCache::new(data)).contains(&shape))
}

/// The aligned components of `layer`, one of `glyph`, as (shape index, mode), in shape order. One that is let go, and a
/// letter that such a one or a component placed by hand keeps out of the row, is not among them: nothing but its stored
/// place says where it stands.
pub fn aligned_components(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> Vec<(usize, AlignMode)> {
    aligned_components_cached(font, glyph, layer, &mut AnchorCache::new(data))
}

/// [`aligned_components`], reading anchors and categories through `cache`: for one that asks about many layers of a font.
pub fn aligned_components_cached(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> Vec<(usize, AlignMode)> {
    if alignment_off(font) {
        return Vec::new();
    }
    let facts = LayerFacts::of(layer);
    let released = released(font, glyph, layer, &facts, cache);
    layer
        .shapes
        .iter()
        .enumerate()
        .filter_map(|(i, s)| match s {
            Shape::Component(c) if !released.contains(&i) => mode_of(&facts, c).map(|m| (i, m)),
            _ => None,
        })
        .collect()
}

/// [`aligned_components`] for a layer of the glyph called `glyph`, by the built-in glyph data where the caller has none of
/// a document. None in a glyph the font does not have.
pub fn aligned_components_with(font: &Font, data: Option<&GlyphData>, glyph: &str, layer: &Layer) -> Vec<(usize, AlignMode)> {
    let Some(glyph) = font.glyph(glyph) else { return Vec::new() };
    match data {
        Some(data) => aligned_components(font, data, glyph, layer),
        None => GlyphData::new().map(|data| aligned_components(font, &data, glyph, layer)).unwrap_or_default(),
    }
}

/// The components of `layer`, one of `glyph`, whose alignment is on and that alignment leaves in their place all the same:
/// those it lets go, and the letters beside one that is let go or placed by hand. None on a layer that cannot be laid out.
pub fn released_components(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> HashSet<usize> {
    if alignment_off(font) { HashSet::new() } else { released(font, glyph, layer, &LayerFacts::of(layer), &mut AnchorCache::new(data)) }
}

/// [`released_components`] of a font that allows alignment.
fn released(font: &Font, glyph: &Glyph, layer: &Layer, facts: &LayerFacts, cache: &mut AnchorCache) -> HashSet<usize> {
    if follows_whole(font, glyph, layer, facts, cache) {
        return HashSet::new();
    }
    let plan = layout(font, glyph, layer, cache, false);
    let parts = plan.ok().flatten().map(|plan| plan.parts).unwrap_or_default();
    parts.into_iter().filter(|p| p.mode.is_some() && !p.aligned).map(|p| p.shape).collect()
}

/// Whether alignment can leave no component of `layer` in its place: nothing is placed by hand and nothing can be let go.
/// It reads no anchors, so it answers for most layers before they are laid out.
fn follows_whole(font: &Font, glyph: &Glyph, layer: &Layer, facts: &LayerFacts, cache: &mut AnchorCache) -> bool {
    let mut parts = layer.shapes.iter().filter_map(|s| match s {
        Shape::Component(c) if !is_painted_pixel(c) => Some(c),
        _ => None,
    });
    parts.all(|c| match facts.alignment(c) {
        Alignment::Disabled => false,
        Alignment::Forced | Alignment::Horizontal => true,
        Alignment::Default if facts.has_paths => false,
        Alignment::Default => match cache.kind(font, &c.glyph) {
            Kind::Letter => true,
            Kind::Number => !facts.is_lone() || !has_own_metrics(glyph, layer),
            Kind::Unknown | Kind::Other => false,
        },
    })
}

/// Whether automatic alignment gives `layer`, one of `glyph`, its width and sidebearings. If not, they are the designer's
/// and no edit of a base changes them. It does when the font allows alignment, the layer has no drawing of its own, and
/// its first component stands in the row. A layer that cannot be laid out counts by its settings alone.
pub fn derives_width(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> bool {
    derives_width_cached(font, glyph, layer, &mut AnchorCache::new(data))
}

/// [`derives_width`], reading anchors and categories through `cache`: for one that asks about many layers of a font.
pub fn derives_width_cached(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> bool {
    let facts = LayerFacts::of(layer);
    let first = facts.first(layer).filter(|_| !alignment_off(font) && !facts.has_paths);
    let Some(first) = first else { return false };
    if first != Alignment::Default || has_part_by_hand(layer) {
        return joins_row(first, has_part_by_hand(layer));
    }
    follows_whole(font, glyph, layer, &facts, cache)
        || layout(font, glyph, layer, cache, false).map_or(true, |plan| plan.is_some_and(|plan| plan.width.is_some()))
}

/// Whether the settings of `layer` ask alignment for its width: the font allows alignment, the layer has no drawing of its own,
/// and the alignment of its first component is on. Where [`derives_width`] says no all the same, alignment leaves that component
/// in its place, and an offset key (`=+10`) has no derived value to add to.
pub fn asks_for_width(font: &Font, layer: &Layer) -> bool {
    let facts = LayerFacts::of(layer);
    !alignment_off(font) && !facts.has_paths && facts.first(layer).is_some_and(|first| first != Alignment::Disabled)
}

/// [`derives_width`] by the built-in glyph data where the caller has none of a document.
pub fn derives_width_with(font: &Font, data: Option<&GlyphData>, glyph: &Glyph, layer: &Layer) -> bool {
    match data {
        Some(data) => derives_width(font, data, glyph, layer),
        None => GlyphData::new().is_ok_and(|data| derives_width(font, &data, glyph, layer)),
    }
}

/// `layer` of `glyph` with the components just added to it, those from shape index `from` on, side by side where alignment
/// leaves them in their place. `None` when alignment places them all, and on a layer with something drawn or placed by hand.
/// - Where alignment gives the layer its width, they join the row: their alignment is forced. The gaps that the row had in
///   the font `before` they were added stay ([`Before`]).
/// - Else each begins where the layer, or the one before it, ends, and the width takes them in. A mark stays with the letter
///   added before it. Behind a row that something else has ended the width stays that of the row, and they begin where the
///   last component ends.
pub fn beside_the_rest(before: &Font, font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer, from: usize) -> Option<Layer> {
    let facts = LayerFacts::of(layer);
    if alignment_off(font) || facts.has_paths || has_part_by_hand(layer) {
        return None;
    }
    let mut cache = AnchorCache::new(data);
    let mut left = released(font, glyph, layer, &facts, &mut cache);
    left.retain(|shape| *shape >= from);
    if left.is_empty() {
        return None;
    }
    let mut before = Before::new(before);
    let plan = plan_layer_after(&mut before, font, glyph, layer, &mut cache).ok()??;
    if plan.width.is_some()
        && let Some(joined) = joined_to_row(&mut before, font, glyph, layer, &left, &mut cache)
    {
        return Some(joined);
    }
    let old = layer.shapes.iter().take(from).any(|s| matches!(s, Shape::Component(c) if !is_painted_pixel(c)));
    let ends = plan.parts.iter().filter(|p| p.shape < from && p.attached.is_none() && !p.unattached).map(|p| {
        let [a, b, _, _, x, _] = p.transform.affine().as_coeffs();
        x + (a * p.advance).min(0.0) + p.advance * a.hypot(b)
    });
    let start = match (old, plan.width) {
        (false, _) => 0.0,
        (true, None) => layer.width,
        (true, Some(width)) => ends.fold(width, f64::max),
    };
    let mut out = layer.clone();
    let (mut pen, mut last, mut bases) = (start, None, 0usize);
    for part in plan.parts.iter().filter(|p| p.shape >= from) {
        let Some(Shape::Component(c)) = out.shapes.get_mut(part.shape) else { continue };
        let mark = (old || bases > 0) && category_of(font, data, &c.glyph) == Some(Category::Mark);
        let x = if mark { last } else { Some(pen) };
        if let Some(x) = x.filter(|_| part.unattached || left.contains(&part.shape)) {
            let [.., y] = c.affine().as_coeffs();
            c.transform = with_translation(&c.transform, x, y);
        }
        if !mark && part.attached.is_none() {
            last = Some(pen);
            bases = bases.saturating_add(1);
            pen += part.advance;
        }
    }
    if bases == 0 || !in_range(pen) {
        return None;
    }
    if plan.width.is_none() {
        out.width = pen;
        glyphcraft_model::guide_follow::follow_width(&mut out, layer.width, glyphcraft_model::guide_follow::BothGuides::of(font));
    }
    Some(out)
}

/// `layer` with the components `added` in the row that gives it its width, for good. `None` when one of them is a mark, or
/// cannot stand in the row because something before it has ended it.
fn joined_to_row(before: &mut Before, font: &Font, glyph: &Glyph, layer: &Layer, added: &HashSet<usize>, cache: &mut AnchorCache) -> Option<Layer> {
    let mut out = layer.clone();
    for shape in added {
        let Some(Shape::Component(c)) = out.shapes.get_mut(*shape) else { continue };
        if category_of(font, cache.data(), &c.glyph) == Some(Category::Mark) {
            return None;
        }
        c.info.alignment = Alignment::Forced;
    }
    let plan = plan_layer(font, glyph, &out, cache).ok()??;
    if !plan.parts.iter().filter(|p| added.contains(&p.shape)).all(|p| p.in_row) {
        return None;
    }
    Some(align_layer_after(before, font, glyph, &out, cache).ok()?.unwrap_or(out))
}

/// The aligned placement of the components of `glyph`'s layer `layer`, in shape order; empty
/// when none is aligned. `data` is the document's glyph data, which says what a mark is.
pub fn aligned_placement(font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> Result<Vec<Placement>, ComponentsError> {
    let (g, l) = find_layer(font, glyph, layer)?;
    let Some(plan) = plan_layer(font, g, l, &mut AnchorCache::new(data))? else { return Ok(Vec::new()) };
    Ok(plan
        .parts
        .into_iter()
        .filter(|p| p.aligned)
        .filter_map(|p| p.mode.map(|mode| Placement { shape: p.shape, mode, transform: p.transform }))
        .collect())
}

/// Where its anchors put the component at shape index `shape` of `glyph`'s layer `layer`, aligned or not; `None` when it
/// attaches to nothing before it.
pub fn anchored_place(font: &Font, data: &GlyphData, glyph: &str, layer: &str, shape: usize) -> Result<Option<Point>, ComponentsError> {
    let (g, l) = find_layer(font, glyph, layer)?;
    Ok(anchored_places(font, g, l, &mut AnchorCache::new(data))?.into_iter().find(|(at, _)| *at == shape).map(|(_, place)| place))
}

/// [`anchored_place`] for each component of a layer in hand that attaches to one before it, by shape index.
pub fn anchored_places(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> Result<Vec<(usize, Point)>, ComponentsError> {
    let plan = layout(font, glyph, layer, cache, true)?;
    Ok(plan.into_iter().flat_map(|plan| plan.parts).filter_map(|p| Some((p.shape, p.attached?))).collect())
}

/// Why an aligned component stands where it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It has a place beside other shapes, and nothing holds it there.
    Beside,
    /// It is all there is on the layer, which takes its width. Its height is the designer's.
    Alone,
    /// An anchor of what stands before it holds it: the anchor's name, without the `#` of `#exit`.
    Held(String),
    /// An accent hangs on this anchor of it: the letter is held like the accent.
    Carries(String),
}

/// Why each component of `layer` that is aligned in both directions, hangs on an anchor or is all there is on it, stands
/// where it does, by shape index in shape order.
pub fn standing(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> Result<Vec<(usize, Standing)>, ComponentsError> {
    let Some(plan) = plan_layer(font, glyph, layer, &mut AnchorCache::new(data))? else { return Ok(Vec::new()) };
    let alone = layer.shapes.iter().filter(|s| !matches!(s, Shape::Component(c) if is_painted_pixel(c))).count() < 2;
    // What stands by no anchor: the letters of the glyph, of which one that is aligned sideways only counts too.
    let letters: Vec<usize> = plan.parts.iter().filter(|p| p.aligned && p.held.is_none()).map(|p| p.shape).collect();
    let told = plan.parts.into_iter().filter(|p| p.aligned && (alone || p.held.is_some() || p.mode == Some(AlignMode::Full)));
    let mut all: Vec<(usize, Standing)> = told
        .map(|p| {
            let standing = match p.held {
                Some(held) => Standing::Held(held.anchor),
                None if alone => Standing::Alone,
                None => Standing::Beside,
            };
            (p.shape, standing)
        })
        .collect();
    carrier(font, layer, &letters, &mut all);
    Ok(all)
}

/// The one letter of a built glyph is held too, where an accent hangs on it: of several letters side by side each can still be
/// dragged off its place. An accent hangs on the last part before it that has the anchor, which may be a letter that was freed.
/// A letter that joins the one before it at `exit` is not held by that.
fn carrier(font: &Font, layer: &Layer, letters: &[usize], all: &mut Vec<(usize, Standing)>) {
    let &[letter] = letters else { return };
    let offers = |shape: &Shape, anchor: &str| {
        let Shape::Component(part) = shape else { return false };
        let own = font.glyph(&part.glyph).and_then(|glyph| glyph.layers.iter().find(|own| own.id == layer.master));
        own.is_some_and(|own| own.anchors.iter().any(|own| *own.name == *anchor))
    };
    let hung = all.iter().find_map(|(at, how)| match how {
        Standing::Held(anchor) if anchor != "exit" && layer.shapes.iter().take(*at).rposition(|shape| offers(shape, anchor)) == Some(letter) => {
            Some(anchor.clone())
        }
        _ => None,
    });
    let Some(anchor) = hung else { return };
    all.retain(|(at, _)| *at != letter);
    all.push((letter, Standing::Carries(anchor)));
    all.sort_by_key(|(at, _)| *at);
}

/// The anchor a component stands on, and what offers it.
#[derive(Clone, Debug, PartialEq)]
pub struct Hold {
    /// Index into `Layer::shapes`.
    pub shape: usize,
    /// The anchor's name, without the `#` of `#exit`.
    pub anchor: String,
    /// The component of the layer that offers the anchor, then the one of that component's glyph it has it from, and so on
    /// down to the glyph the anchor is stored in. Empty for the layer's own drawing.
    pub by: Vec<Step>,
    /// Where the anchor puts the component.
    pub at: Point,
}

/// A component on the way to where an anchor is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Index into the shapes of its layer.
    pub shape: usize,
    pub glyph: String,
}

/// The anchor each aligned component of `layer` stands on (`exit` for a cursive join), in shape order: of a component
/// aligned in both directions or across only.
pub fn held_by(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> Result<Vec<Hold>, ComponentsError> {
    let mut cache = AnchorCache::new(data);
    let Some(plan) = plan_layer(font, glyph, layer, &mut cache)? else { return Ok(Vec::new()) };
    let aligned = plan.parts.into_iter().filter(|p| p.mode.is_some());
    Ok(aligned.filter_map(|p| Some(hold(font, layer, p.shape, p.held?, &mut cache))).collect())
}

/// The anchor for each component of `layer`, aligned or not, that finds one among what is before it, with every component
/// taken to stand where it is stored. One that is aligned across only keeps its height. Empty when the font turns
/// automatic alignment off.
pub fn holds_in_place(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> Result<Vec<Hold>, ComponentsError> {
    let mut still = layer.clone();
    for shape in &mut still.shapes {
        // A pixel whose alignment is off is painted, and takes no part.
        if let Shape::Component(c) = shape
            && !is_pixel_glyph(&c.glyph)
        {
            c.info.alignment = Alignment::Disabled;
        }
    }
    let mut cache = AnchorCache::new(data);
    let Some(plan) = layout(font, glyph, &still, &mut cache, true)? else { return Ok(Vec::new()) };
    let across: HashSet<usize> =
        aligned_components(font, data, glyph, layer).into_iter().filter(|(_, mode)| *mode == AlignMode::Horizontal).map(|(i, _)| i).collect();
    let mut out = Vec::new();
    for p in plan.parts {
        let Some(held) = p.held else { continue };
        let mut found = hold(font, layer, p.shape, held, &mut cache);
        if across.contains(&p.shape)
            && let Some(Shape::Component(c)) = layer.shapes.get(p.shape)
        {
            let [.., y] = c.affine().as_coeffs();
            found.at.y = y;
        }
        out.push(found);
    }
    Ok(out)
}

fn hold(font: &Font, layer: &Layer, shape: usize, held: Held, cache: &mut AnchorCache) -> Hold {
    let by = held.by.map(|by| way_to(font, layer, by, &held.name, cache)).unwrap_or_default();
    Hold { shape, by, anchor: held.anchor, at: held.at }
}

/// The way from the component `by` of `layer` to where its anchor `name` is stored. It goes by names: in a ligature made of
/// ligatures, whose numbers change twice, it may end at another letter than the one that has the anchor.
fn way_to(font: &Font, layer: &Layer, by: usize, name: &str, cache: &mut AnchorCache) -> Vec<Step> {
    let mut out = Vec::new();
    let (mut layer, mut by, mut name) = (layer, by, name.to_string());
    while out.len() < MAX_COMPONENT_DEPTH {
        let Some(Shape::Component(c)) = layer.shapes.get(by) else { break };
        out.push(Step { shape: by, glyph: c.glyph.clone() });
        let Some(below) = font.glyph(&c.glyph).and_then(|g| base_layer(font, g, layer, c)) else { break };
        // A flip exchanges the names both ways.
        name = placed_anchor_name(c, &name);
        let Ok(anchors) = cache.get(font, &c.glyph, &below.id) else { break };
        // A ligature numbers the anchors of its parts, and a component with a chosen anchor passes on its own by that name.
        let plain = name.split('_').next().unwrap_or_default();
        let Some(anchor) = anchors.iter().find(|a| a.name == name).or_else(|| anchors.iter().find(|a| a.name == plain)) else { break };
        let AnchorSource::Component { component, .. } = anchor.source else { break };
        name.clone_from(&anchor.name);
        (layer, by) = (below, component);
    }
    out
}

/// A component attached through its anchors to a glyph before it on the layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attachment {
    /// Index into `Layer::shapes`.
    pub shape: usize,
    /// Where the component is.
    pub stored: Point,
    /// Where its anchor pair puts it.
    pub wanted: Point,
    /// The component is aligned horizontally only.
    pub horizontal: bool,
}

/// What automatic alignment says about a layer as it is stored.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerAlignment {
    /// The components attached through anchors that automatic alignment applies to: the aligned
    /// ones, and on a layer of components only also those whose alignment is turned off.
    pub attachments: Vec<Attachment>,
    /// The components aligned now ([`aligned_components`]), in shape order.
    pub aligned: Vec<usize>,
    /// The width the aligned components give the layer; `None` when it is not derived (the first
    /// base is not in the row, the layer has paths, or a component's glyph is missing).
    pub width: Option<f64>,
    /// Aligned marks that found no anchor to attach to among the components before them, in shape
    /// order. They stay where they are and add nothing to the width.
    pub unattached: Vec<usize>,
}

/// Where automatic alignment puts what is on `layer`, without changing it. Components whose
/// alignment is off stand where they are, as [`align_layer`] leaves them. Empty when the font
/// turns automatic alignment off.
pub fn layer_alignment(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> Result<LayerAlignment, ComponentsError> {
    let Some(plan) = layout(font, glyph, layer, cache, true)? else { return Ok(LayerAlignment::default()) };
    let has_paths = LayerFacts::of(layer).has_paths;
    let mut out = LayerAlignment::default();
    for p in &plan.parts {
        let Some(Shape::Component(c)) = layer.shapes.get(p.shape) else { continue };
        if p.aligned {
            out.aligned.push(p.shape);
        }
        let applies = p.mode.is_some() || (!has_paths && c.info.alignment == Alignment::Disabled);
        if let Some(wanted) = p.attached.filter(|_| applies) {
            let [.., x, y] = c.affine().as_coeffs();
            let horizontal = p.mode == Some(AlignMode::Horizontal);
            let wanted = if horizontal { Point::new(wanted.x, y) } else { wanted };
            out.attachments.push(Attachment { shape: p.shape, stored: Point::new(x, y), wanted, horizontal });
        }
    }
    if !out.aligned.is_empty() && plan.parts.iter().all(|p| p.source.is_some()) {
        out.width = plan.width;
    }
    out.unattached = plan.parts.iter().filter(|p| p.unattached && p.mode.is_some()).map(|p| p.shape).collect();
    Ok(out)
}

/// `glyph`'s layer `layer` with its aligned components placed and its width and sidebearings
/// derived ([`crate::metrics::derived_metrics`]); `None` when nothing would change.
pub fn align_layer(font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> Result<Option<Layer>, ComponentsError> {
    let (g, l) = find_layer(font, glyph, layer)?;
    align_layer_cached(font, g, l, &mut AnchorCache::new(data))
}

/// [`align_layer`] for a glyph and layer in hand, reading anchors through `cache`. The layer need
/// not be in `font` yet: only its components' glyphs are read from there.
pub fn align_layer_cached(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> Result<Option<Layer>, ComponentsError> {
    Ok(plan_layer(font, glyph, layer, cache)?.and_then(|plan| laid_out(font, layer, &plan)))
}

/// The font before a change, which says what gaps the rows of bases had ([`align_layer_after`]).
pub struct Before<'a> {
    font: &'a Font,
    /// The glyphs that the change renamed.
    renamed: Option<&'a Renamed>,
    /// For the anchors of `font`; made for the first layer that asks.
    cache: Option<AnchorCache>,
}

impl<'a> Before<'a> {
    /// `font`, before a change that renamed no glyph.
    pub fn new(font: &'a Font) -> Self {
        Self { font, renamed: None, cache: None }
    }

    /// `font`, before a change that renamed the glyphs `renamed`.
    pub(crate) fn renamed(font: &'a Font, renamed: &'a Renamed) -> Self {
        Self { font, renamed: Some(renamed), cache: None }
    }

    /// The name that the glyph now called `name` had.
    fn name_of<'n>(&self, name: &'n str) -> &'n str
    where
        'a: 'n,
    {
        self.renamed.and_then(|renamed| renamed.get(name)).map_or(name, String::as_str)
    }

    /// The gaps that stay in `row`, the bases in the row of `glyph`'s layer `layer`, by the shape index of the later base.
    /// - A gap belongs to two neighbours. It stays between the same two glyphs, and only if nothing but alignment has moved
    ///   one of them towards or away from the other since.
    /// - It grows and shrinks with them where they and their distance were scaled alike, as when the units per em change.
    /// - None from a layer that did not agree with itself ([`stored_gaps`]): it was out of date.
    /// - None for a glyph that the change unlocked: its bases may have changed while it was locked, which looks like a gap.
    fn gaps(&mut self, glyph: &Glyph, layer: &Layer, row: &[RowBase], data: &GlyphData) -> Option<BTreeMap<usize, f64>> {
        let font = self.font;
        let was = font.glyph(self.name_of(&glyph.name))?;
        if was.info.locked && !glyph.info.locked {
            return None;
        }
        let old = was.layers.iter().find(|l| l.id == layer.id)?;
        let cache = self.cache.get_or_insert_with(|| AnchorCache::new(data));
        let plan = plan_layer(font, was, old, cache).ok()??;
        let old_row = row_of(old, &plan);
        let gaps = stored_gaps(old, &plan, &old_row)?;
        if gaps.iter().all(|gap| *gap == 0.0) {
            return None;
        }
        let old_pairs: Vec<(&RowBase, &RowBase, f64)> =
            old_row.iter().zip(old_row.iter().skip(1)).zip(gaps.iter().skip(1)).map(|((a, b), gap)| (a, b, *gap)).collect();
        let mut out = BTreeMap::new();
        let mut next = 0usize;
        for (a, b) in row.iter().zip(row.iter().skip(1)).filter(|(_, b)| !b.joined) {
            let names = (self.name_of(a.name), self.name_of(b.name));
            let apart = b.stored - a.stored;
            let gap_now = apart - (b.planned - a.planned);
            let found = old_pairs.iter().enumerate().skip(next).find_map(|(at, (old_a, old_b, gap))| {
                if (old_a.name, old_b.name) != names {
                    return None;
                }
                let old_apart = old_b.stored - old_a.stored;
                let unmoved = (apart - old_apart).abs() <= SAME;
                // At the end of a drag the layer has been aligned already, once for each step of it.
                let aligned = (gap_now - gap).abs() < ROUNDING;
                if unmoved || aligned {
                    return Some((at, *gap));
                }
                let scale = if old_a.advance > 0.0 { a.advance / old_a.advance } else { 1.0 };
                let scaled = scale != 1.0 && (apart - old_apart * scale).abs() <= SCALED;
                scaled.then_some((at, if *gap == 0.0 { 0.0 } else { gap_now }))
            });
            let Some((at, gap)) = found else { continue };
            next = at.saturating_add(1);
            if gap != 0.0 && gap > -a.advance {
                out.insert(b.shape, gap);
            }
        }
        Some(out)
    }
}

/// A base in the row of a layer.
struct RowBase<'a> {
    shape: usize,
    name: &'a str,
    /// Its horizontal place in the layer, and in the layout of the layer without gaps.
    stored: f64,
    planned: f64,
    /// How far it reaches along the row.
    advance: f64,
    /// `#exit` and `#entry` join it to the one before it.
    joined: bool,
}

/// The bases in the row of `layer`, in shape order. `plan` is its layout without gaps.
fn row_of<'a>(layer: &'a Layer, plan: &LayerPlan) -> Vec<RowBase<'a>> {
    let bases = plan.parts.iter().filter(|p| p.in_row);
    bases
        .filter_map(|p| {
            let Some(Shape::Component(c)) = layer.shapes.get(p.shape) else { return None };
            let [a, b, _, _, stored, _] = c.affine().as_coeffs();
            let [_, _, _, _, planned, _] = p.transform.affine().as_coeffs();
            Some(RowBase { shape: p.shape, name: &c.glyph, stored, planned, advance: p.advance * a.hypot(b), joined: p.held.is_some() })
        })
        .collect()
}

/// The gap before each base in `row`, the row of `layer`: how much further from the base before it it stands than the advances have
/// it, below 0 where it is closer. `None` when the layer is not what alignment and such gaps make of it: the first base
/// stands elsewhere, a joined base is off its anchor, a base stands before the one it follows, a glyph is missing, or the
/// width is not the end of the row.
fn stored_gaps(layer: &Layer, plan: &LayerPlan, row: &[RowBase]) -> Option<Vec<f64>> {
    let width = plan.width?;
    if plan.parts.iter().any(|p| p.in_row && p.source.is_none()) {
        return None;
    }
    let mut out = Vec::with_capacity(row.len());
    let mut before: Option<&RowBase> = None;
    let mut off = 0.0;
    for base in row {
        let now = base.stored - base.planned;
        let gap = if (now - off).abs() < ROUNDING { 0.0 } else { now - off };
        if gap != 0.0 && (base.joined || before.is_none_or(|before| gap <= -before.advance)) {
            return None;
        }
        out.push(gap);
        (before, off) = (Some(base), now);
    }
    ((layer.width - width - off).abs() < ROUNDING).then_some(out)
}

/// [`align_layer_cached`] after a change: the gaps that the row of the layer had in the font `before` it stay ([`Before`]).
pub fn align_layer_after(
    before: &mut Before,
    font: &Font,
    glyph: &Glyph,
    layer: &Layer,
    cache: &mut AnchorCache,
) -> Result<Option<Layer>, ComponentsError> {
    Ok(plan_layer_after(before, font, glyph, layer, cache)?.and_then(|plan| laid_out(font, layer, &plan)))
}

/// [`plan_layer`] with the gaps that the row had in the font `before` the change.
pub(crate) fn plan_layer_after(
    before: &mut Before,
    font: &Font,
    glyph: &Glyph,
    layer: &Layer,
    cache: &mut AnchorCache,
) -> Result<Option<LayerPlan>, ComponentsError> {
    let Some(plan) = plan_layer(font, glyph, layer, cache)? else { return Ok(None) };
    if plan.parts.iter().filter(|p| p.in_row).skip(1).all(|p| p.held.is_some()) {
        return Ok(Some(plan));
    }
    match before.gaps(glyph, layer, &row_of(layer, &plan), cache.data()) {
        Some(gaps) if !gaps.is_empty() => layout_with(font, glyph, layer, cache, false, gaps),
        _ => Ok(Some(plan)),
    }
}

/// `layer` as `plan` lays it out; `None` when nothing would change.
fn laid_out(font: &Font, layer: &Layer, plan: &LayerPlan) -> Option<Layer> {
    let moves = plan.parts.iter().any(|p| p.mode.is_some() && layer.shapes.get(p.shape).is_some_and(|s| !same_transform(s, &p.transform)));
    let resizes = plan.width.is_some_and(|w| w != layer.width);
    if !moves && !resizes {
        return None;
    }
    let mut out = layer.clone();
    for p in plan.parts.iter().filter(|p| p.mode.is_some()) {
        if let Some(Shape::Component(c)) = out.shapes.get_mut(p.shape) {
            c.transform = p.transform;
        }
    }
    if let Some(w) = plan.width {
        let before = out.width;
        out.width = w;
        glyphcraft_model::guide_follow::follow_width(&mut out, before, glyphcraft_model::guide_follow::BothGuides::of(font));
    }
    Some(out)
}

fn same_transform(shape: &Shape, t: &Transform) -> bool {
    matches!(shape, Shape::Component(c) if c.transform == *t)
}

pub(crate) fn find_layer<'a>(font: &'a Font, glyph: &str, layer: &str) -> Result<(&'a Glyph, &'a Layer), ComponentsError> {
    let g = font.glyph(glyph).ok_or_else(|| ComponentsError::MissingGlyph(glyph.to_string()))?;
    let l = g
        .layers
        .iter()
        .find(|l| l.id == layer)
        .ok_or_else(|| ComponentsError::MissingLayer { glyph: glyph.to_string(), layer: layer.to_string() })?;
    Ok((g, l))
}

/// The font-wide Disable Automatic Alignment setting is on.
pub(crate) fn alignment_off(font: &Font) -> bool {
    font.info.settings.disables_automatic_alignment == Some(true)
}

/// What decides a `Default` component's alignment.
struct LayerFacts {
    /// A path, or a drawn shape the model keeps raw, is on the layer.
    has_paths: bool,
    components: usize,
    /// The components that are not painted pixels.
    parts: usize,
    /// The layer is built from a recipe ([`crate::auto_layer`]) and holds components only. The recipe is all that says where
    /// they stand, so alignment that is left to the layer places every category, as a forced one does.
    automatic: bool,
}

impl LayerFacts {
    fn of(layer: &Layer) -> Self {
        let has_paths = layer.shapes.iter().any(|s| matches!(s, Shape::Path(_) | Shape::Raw(_)));
        let (mut components, mut parts) = (0, 0);
        for shape in &layer.shapes {
            if let Shape::Component(c) = shape {
                components += 1;
                parts += usize::from(!is_painted_pixel(c));
            }
        }
        Self { has_paths, components, parts, automatic: !has_paths && layer_recipe(layer).is_some() }
    }

    /// The alignment of a component of the layer.
    fn alignment(&self, c: &Component) -> Alignment {
        if self.automatic && c.info.alignment == Alignment::Default { Alignment::Forced } else { c.info.alignment }
    }

    /// The alignment of the first component of `layer`, whose facts these are.
    fn first(&self, layer: &Layer) -> Option<Alignment> {
        layer.shapes.iter().find_map(|s| match s {
            Shape::Component(c) if !is_painted_pixel(c) => Some(self.alignment(c)),
            _ => None,
        })
    }

    /// The layer holds one component and nothing drawn.
    fn is_lone(&self) -> bool {
        !self.has_paths && self.parts == 1
    }
}

/// How the settings align a component, whatever its category.
fn mode_of(facts: &LayerFacts, c: &Component) -> Option<AlignMode> {
    match c.info.alignment {
        Alignment::Disabled => None,
        Alignment::Default if facts.has_paths => None,
        Alignment::Horizontal => Some(AlignMode::Horizontal),
        Alignment::Default | Alignment::Forced if facts.is_lone() => Some(AlignMode::Horizontal),
        Alignment::Default | Alignment::Forced => Some(AlignMode::Full),
    }
}

/// What a component is to alignment, by the category of its glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Letter,
    Number,
    /// A glyph without a category. It counts as a letter, or as a mark when it has an anchor to attach with.
    Unknown,
    /// Punctuation, a mark, a symbol, a category of the designer's, or a part without a category: a name that begins
    /// with an underscore.
    Other,
}

/// The [`Kind`] of the glyph called `name`: by its category in the font, else by `data`.
pub(crate) fn kind_of(font: &Font, data: &GlyphData, name: &str) -> Kind {
    let stored = font.glyph(name).is_some_and(|g| g.info.category.is_some());
    match category_of(font, data, name) {
        Some(Category::Letter) => Kind::Letter,
        Some(Category::Number) => Kind::Number,
        None if !stored && !name.starts_with('_') => Kind::Unknown,
        _ => Kind::Other,
    }
}

/// The ends of glyph names whose figures all have one width.
const ONE_WIDTH: [&str; 4] = ["tf", "tosf", "tnum", "full"];

/// Whether the name of a glyph says that all figures of its kind have one width, as `one.tf` does.
pub fn says_one_width(name: &str) -> bool {
    name.split('.').skip(1).any(|end| ONE_WIDTH.contains(&end))
}

/// Whether the number that `glyph`'s layer `layer` is made of has a width of its own there: a metrics key other than an
/// offset, or a name that says all figures of its kind are of one width.
fn has_own_metrics(glyph: &Glyph, layer: &Layer) -> bool {
    says_one_width(&glyph.name) || crate::metrics::has_keys(glyph, layer)
}

/// The number that is all there is on `layer`, with its alignment left to the layer.
fn lone_number<'a>(font: &Font, data: &GlyphData, layer: &'a Layer) -> Option<(usize, &'a Component)> {
    let facts = LayerFacts::of(layer);
    let mut parts = layer.shapes.iter().enumerate().filter_map(|(i, s)| match s {
        Shape::Component(c) if !is_painted_pixel(c) => Some((i, c)),
        _ => None,
    });
    let (at, c) = parts.next().filter(|_| facts.is_lone())?;
    (facts.alignment(c) == Alignment::Default && kind_of(font, data, &c.glyph) == Kind::Number).then_some((at, c))
}

/// The number, by shape index, that is all there is on a layer in both fonts and that a width of its own ([`has_own_metrics`]) kept
/// from being aligned in the first one but not in the second. Each font comes with the glyph and the layer. A glyph with another
/// name counts as the same one while the place and the width are the same. None where an offset key took the other key's place:
/// it asks alignment for the width.
pub(crate) fn freed_number(data: &GlyphData, was: (&Font, &Glyph, &Layer), now: (&Font, &Glyph, &Layer)) -> Option<usize> {
    if !has_own_metrics(was.1, was.2) || has_own_metrics(now.1, now.2) || crate::metrics::offsets(now.1, now.2) != (0.0, 0.0) {
        return None;
    }
    let ((_, before), (at, after)) = (lone_number(was.0, data, was.2)?, lone_number(now.0, data, now.2)?);
    let same_place = before.transform == after.transform && was.2.width == now.2.width;
    (same_place || (was.1.name == now.1.name && before.glyph == after.glyph)).then_some(at)
}

/// How far to the right the italic angle brings the component that is all there is on `layer`; 0 where it brings nothing.
pub(crate) fn lone_lean(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> f64 {
    if !LayerFacts::of(layer).is_lone() {
        return 0.0;
    }
    let mut parts = layer.shapes.iter().filter_map(|s| match s {
        Shape::Component(c) if matches!(c.info.alignment, Alignment::Default | Alignment::Forced) => Some(c),
        _ => None,
    });
    parts.next().map_or(0.0, |c| {
        let [.., y] = c.affine().as_coeffs();
        lean(font, data, glyph, layer, y)
    })
}

/// How far to the right the italic angle brings a component that stands `y` above the baseline, on the font's grid.
fn lean(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer, y: f64) -> f64 {
    let angle = font.master(&layer.master).ok().and_then(|m| glyph_italic_angle(font, m, Some(glyph), Some(data))).unwrap_or(0.0);
    if angle == 0.0 || y == 0.0 {
        return 0.0;
    }
    let grid = &font.info.settings;
    round_to_grid(y * angle.to_radians().tan(), grid_step(grid.grid_length.unwrap_or(1.0), grid.grid_sub_division.unwrap_or(1.0)))
}

/// One component as the layout leaves it.
pub(crate) struct Planned {
    pub(crate) shape: usize,
    /// `None`: not aligned, the stored transform is kept.
    pub(crate) mode: Option<AlignMode>,
    pub(crate) transform: Transform,
    /// The width of its glyph there.
    advance: f64,
    /// Stands in the row of bases, which gives the width.
    pub(crate) in_row: bool,
    /// It is aligned: it stands in the row or on an anchor, or is a mark that waits for one. A mark that waits releases the
    /// letters beside it all the same.
    aligned: bool,
    /// A mark that found no anchor to attach to, or a painted pixel: left where it is, not a base.
    pub(crate) unattached: bool,
    /// Where the anchor pair of an attached component puts it, aligned or not.
    attached: Option<Point>,
    /// What holds it where it is put; `None` for one that only follows the advance of what is before it.
    held: Option<Held>,
    /// The base glyph and the id of its layer that was read; `None` when the glyph is missing.
    pub(crate) source: Option<(String, String)>,
    /// For a base read at an intermediate layer's location ([`BaseRead::Located`]), that location
    /// by axis tag; its outline is the base interpolated there.
    pub(crate) located: Option<BTreeMap<String, f64>>,
}

/// The anchor that holds a component.
struct Held {
    /// Its name for messages, without the `#` of `#exit`.
    anchor: String,
    /// Its name on what offers it.
    name: String,
    /// The shape that offers it; `None` for the layer's own drawing.
    by: Option<usize>,
    /// Where it puts the component.
    at: Point,
}

/// The layout of one layer.
pub(crate) struct LayerPlan {
    pub(crate) parts: Vec<Planned>,
    /// The derived width, with the offsets; `None` when the layer's width is not derived.
    pub(crate) width: Option<f64>,
}

/// Anchors of one cluster in the composite's coordinates, by name.
type Cluster = HashMap<String, Target>;

#[derive(Clone, Copy)]
struct Target {
    at: Point,
    /// The shape that offers it; `None` for the layer's own drawing.
    by: Option<usize>,
}

/// The layout of `layer`; `None` when no component of it is aligned.
pub(crate) fn plan_layer(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> Result<Option<LayerPlan>, ComponentsError> {
    layout(font, glyph, layer, cache, false)
}

/// Bases joined by `#exit` and `#entry`, each to the one before it.
struct Chain {
    /// Where its leftmost advance box belongs.
    start: f64,
    /// Where its leftmost advance box starts as laid out.
    left: f64,
    /// Its first base is not in the row, so the chain stays with it.
    fixed: bool,
}

/// [`plan_layer`]; with `always` also for a layer none of whose components is aligned.
fn layout(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache, always: bool) -> Result<Option<LayerPlan>, ComponentsError> {
    layout_with(font, glyph, layer, cache, always, BTreeMap::new())
}

/// [`layout`] with `gaps` in the row ([`Known::gaps`]).
fn layout_with(
    font: &Font,
    glyph: &Glyph,
    layer: &Layer,
    cache: &mut AnchorCache,
    always: bool,
    gaps: BTreeMap<usize, f64>,
) -> Result<Option<LayerPlan>, ComponentsError> {
    let mut known = Known { by_hand: has_part_by_hand(layer), gaps, ..Known::default() };
    let Some(mut run) = lay_out(font, glyph, layer, cache, always, &known)? else { return Ok(None) };
    if !run.joined_on.is_empty() {
        known.joined_on = std::mem::take(&mut run.joined_on);
        let Some(again) = lay_out(font, glyph, layer, cache, always, &known)? else { return Ok(None) };
        run = again;
    }
    // What is let go is known once the anchors of the whole layer are; it releases the letters before it too.
    if run.lets_go && !known.by_hand {
        known.by_hand = true;
        let Some(again) = lay_out(font, glyph, layer, cache, always, &known)? else { return Ok(None) };
        run = again;
    }
    let Run { plan, chains, .. } = run;
    // How far a chain reaches left of its start is known once it is laid out. What attaches or
    // joins to what depends on names alone, so every run finds the same chains.
    known.shifts = chains.iter().map(|c| if c.fixed { 0.0 } else { (c.start - c.left).max(0.0) }).collect();
    if known.shifts.iter().all(|s| *s <= SAME) {
        return Ok(Some(plan));
    }
    Ok(lay_out(font, glyph, layer, cache, always, &known)?.map(|run| run.plan))
}

/// What is known before one run of [`layout`]: the gaps, and what the runs before it found.
#[derive(Default)]
struct Known {
    /// A component is placed by hand or let go.
    by_hand: bool,
    /// The components that nothing before them holds and that the next one joins by `#exit` and `#entry`: they begin a
    /// chain, and none of them is let go.
    joined_on: HashSet<usize>,
    /// How far to the right of where the bases before it end the first base of each chain is put.
    shifts: Vec<f64>,
    /// How far from the end of the bases before it a base in the row begins, by shape index; 0 for one that is not here.
    gaps: BTreeMap<usize, f64>,
}

/// What one run of [`layout`] gives.
struct Run {
    plan: LayerPlan,
    chains: Vec<Chain>,
    /// The components it let go that the next one joins ([`Known::joined_on`]).
    joined_on: HashSet<usize>,
    /// A component is let go. Anchor names and categories decide it, so every run says the same.
    lets_go: bool,
}

/// One run of [`layout`].
fn lay_out(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache, always: bool, known: &Known) -> Result<Option<Run>, ComponentsError> {
    if alignment_off(font) {
        return Ok(None);
    }
    let facts = LayerFacts::of(layer);
    if facts.components > MAX_LAYER_COMPONENTS {
        return Err(ComponentsError::LimitExceeded { what: "components on one layer", limit: MAX_LAYER_COMPONENTS });
    }
    let modes: Vec<(usize, &Component, Option<AlignMode>)> = layer
        .shapes
        .iter()
        .enumerate()
        .filter_map(|(i, s)| match s {
            Shape::Component(c) => Some((i, c, mode_of(&facts, c))),
            _ => None,
        })
        .collect();
    if !always && modes.iter().all(|(_, _, m)| m.is_none()) {
        return Ok(None);
    }
    let (left, right) = if !facts.has_paths { crate::metrics::offsets(glyph, layer) } else { (0.0, 0.0) };
    let bad = || ComponentsError::BadPlacement { glyph: glyph.name.clone() };

    let mut anchors_of: HashMap<(&str, &str), Arc<[EffectiveAnchor]>> = HashMap::new();
    // The layer's own drawing, with its anchors, stands before the clusters of the components.
    let drawn = usize::from(facts.has_paths);
    let mut clusters: Vec<Cluster> = if facts.has_paths { vec![own_anchors(layer)] } else { Vec::new() };
    let mut chains: Vec<Chain> = Vec::new();
    let mut targets = clusters.iter().map(HashMap::len).sum::<usize>();
    let mut work = targets;
    // The end of the row, and whether a base that is not in it has ended it.
    let (mut pen, mut row_ended) = (left, false);
    let mut parts = Vec::with_capacity(modes.len());
    let mut lets_go = false;
    // The base the last cluster began with, when it is let go.
    let mut last_let_go: Option<usize> = None;
    let mut joined_on = HashSet::new();
    for (shape, c, mode) in modes {
        if c.transform.numbers().iter().any(|v| !v.is_finite()) {
            return Err(bad());
        }
        let [a, b, cc, d, stored_x, stored_y] = c.affine().as_coeffs();
        let base_glyph = font.glyph(&c.glyph);
        let read = base_glyph.and_then(|g| base_read(font, g, layer, c));
        let base_layer = read.as_ref().and_then(BaseRead::layer);
        // A base read at an intermediate layer's location, interpolated there; a smart part
        // follows its own values instead.
        let located = match (base_glyph, &read) {
            (Some(g), Some(BaseRead::Located { location, master, .. })) if g.info.parts.is_empty() => {
                work = work.saturating_add(g.layers.len().saturating_mul(2));
                located_base(cache, font, g, location, master)?.map(|(anchors, width)| (anchors, width, location.clone()))
            }
            _ => None,
        };
        let width = match base_glyph.zip(base_layer) {
            _ if located.is_some() => located.as_ref().map_or(0.0, |(_, w, _)| *w),
            Some((g, bl)) if !g.info.parts.is_empty() => {
                // A smart part advances by its width at its own values. One that cannot be
                // interpolated is drawn as a plain component, so it takes the layer's width.
                work = work.saturating_add(anchor_interpolation_cost(g, c, &bl.master, 0));
                component_width(font, c, &bl.master).ok().flatten().unwrap_or(bl.width)
            }
            Some((_, bl)) => bl.width,
            None => 0.0,
        };
        let anchors: Arc<[EffectiveAnchor]> = match (&located, base_layer) {
            (Some((found, ..)), _) => found.clone(),
            (None, Some(bl)) => match anchors_of.get(&(c.glyph.as_str(), bl.id.as_str())) {
                Some(found) => found.clone(),
                None => {
                    let found = cache.get(font, &c.glyph, &bl.id)?;
                    anchors_of.insert((c.glyph.as_str(), bl.id.as_str()), found.clone());
                    found
                }
            },
            (None, None) => Arc::from(Vec::new()),
        };
        work = work.saturating_add(anchors.len()).saturating_add(1);
        if work > MAX_ALIGN_WORK {
            return Err(ComponentsError::LimitExceeded { what: "alignment steps on one layer", limit: MAX_ALIGN_WORK });
        }
        let (flip_x, flip_y) = (a < 0.0, d < 0.0);
        let mut local: Vec<(String, Point)> =
            anchors.iter().map(|an| (swap_names(&an.name, flip_x, flip_y), Point::new(a * an.x + cc * an.y, b * an.x + d * an.y))).collect();
        if flip_y {
            let plain: Vec<(String, Point)> = local.iter().filter_map(|(name, at)| Some((plain_side(name)?.to_string(), *at))).collect();
            local.extend(plain);
        }

        let painted = is_painted_pixel(c);
        let attach = if painted { None } else { find_target(&local, c.info.anchor.as_deref(), &clusters, drawn) };
        let attached = attach.as_ref().map(|(_, own, target, _)| Point::new(target.at.x - own.x, target.at.y - own.y));
        let joined = clusters
            .get(drawn..)
            .and_then(<[Cluster]>::last)
            .and_then(|prev| prev.get("#exit"))
            .copied()
            .zip(local.iter().find(|(n, _)| n == "#entry").map(|(_, p)| *p));
        // A mark after a base that offers none of its anchors is left where it is rather than set
        // after the base as another letter (`components.underscoreAnchorSnapsToPlainAnchor`).
        let loose = !painted && attach.is_none() && joined.is_none() && !known.joined_on.contains(&shape);
        let kind = mode.filter(|_| loose).map(|_| cache.kind(font, &c.glyph));
        let marks = is_mark(&local);
        let unattached = painted || (loose && !clusters.is_empty() && marks && !matches!(kind, Some(Kind::Letter | Kind::Number)));
        let alignment = facts.alignment(c);
        let let_go = alignment == Alignment::Default
            && match kind {
                Some(Kind::Other) => true,
                Some(Kind::Unknown) => marks,
                Some(Kind::Number) => facts.is_lone() && has_own_metrics(glyph, layer),
                Some(Kind::Letter) | None => false,
            };
        lets_go |= let_go;
        let leans = facts.is_lone() && matches!(alignment, Alignment::Default | Alignment::Forced);
        let lean = if leans { lean(font, cache.data(), glyph, layer, stored_y) } else { 0.0 };
        let held = match (&attach, joined) {
            (Some((_, own, target, name)), _) => {
                let at = Point::new(target.at.x - own.x, target.at.y - own.y);
                Some(Held { anchor: name.clone(), name: name.clone(), by: target.by, at })
            }
            (None, Some((exit, entry))) => {
                let at = Point::new(exit.at.x - entry.x, exit.at.y - entry.y);
                Some(Held { anchor: "exit".to_string(), name: "#exit".to_string(), by: exit.by, at })
            }
            (None, None) => None,
        };
        let (tx, ty, cluster_at, in_row) = match attach {
            Some((cluster, own, target, _)) => {
                let (x, y) = match mode {
                    Some(AlignMode::Full) => (target.at.x - own.x, target.at.y - own.y),
                    Some(AlignMode::Horizontal) => (target.at.x - own.x, stored_y),
                    None => (stored_x, stored_y),
                };
                (x, y, Some(cluster), false)
            }
            None if unattached => (stored_x, stored_y, None, false),
            None => {
                let in_row = !row_ended && mode.is_some() && !let_go && (joined.is_some() || joins_row(alignment, known.by_hand));
                row_ended = !in_row;
                if mode.is_some() && joined.is_some() {
                    joined_on.extend(last_let_go);
                }
                last_let_go = let_go.then_some(shape);
                if in_row && joined.is_none() {
                    pen += known.gaps.get(&shape).copied().unwrap_or(0.0);
                }
                let x = match (mode, joined) {
                    (Some(_), Some((exit, entry))) => exit.at.x - entry.x,
                    _ if !in_row => stored_x,
                    _ => pen + known.shifts.get(chains.len()).copied().unwrap_or(0.0) + (-a * width).max(0.0) + lean,
                };
                let y = match (mode, joined) {
                    (Some(AlignMode::Full), Some((exit, entry))) => exit.at.y - entry.y,
                    (Some(AlignMode::Full), None) if in_row && d >= 0.0 => 0.0,
                    _ => stored_y,
                };
                let box_start = x - if in_row { lean } else { 0.0 } + (a * width).min(0.0);
                let box_end = box_start + width * a.hypot(b);
                match chains.last_mut().filter(|_| mode.is_some() && joined.is_some()) {
                    Some(chain) => {
                        chain.left = chain.left.min(box_start);
                        if in_row {
                            pen = pen.max(box_end);
                        }
                    }
                    None => {
                        chains.push(Chain { start: pen, left: box_start, fixed: !in_row });
                        if in_row {
                            pen = box_end;
                        }
                    }
                }
                clusters.push(Cluster::new());
                (x, y, Some(clusters.len().saturating_sub(1)), in_row)
            }
        };
        let (tx, ty) = (keep_if_same(tx, stored_x), keep_if_same(ty, stored_y));
        if !(in_range(tx) && in_range(ty) && in_range(pen)) {
            return Err(bad());
        }
        if let Some(cluster) = cluster_at.and_then(|i| clusters.get_mut(i)) {
            for (name, p) in local.into_iter().filter(|(n, _)| !n.starts_with('_')) {
                if cluster.insert(name, Target { at: Point::new(p.x + tx, p.y + ty), by: Some(shape) }).is_none() {
                    targets += 1;
                    if targets > MAX_ALIGN_TARGETS {
                        return Err(ComponentsError::LimitExceeded { what: "anchor targets on one layer", limit: MAX_ALIGN_TARGETS });
                    }
                }
            }
        }
        let transform = if mode.is_some() { with_translation(&c.transform, tx, ty) } else { c.transform };
        let aligned = mode.is_some() && (in_row || held.is_some() || unattached);
        let source = base_glyph.zip(base_layer).map(|(g, l)| (g.name.clone(), l.id.clone()));
        parts.push(Planned {
            shape,
            mode,
            transform,
            advance: width,
            in_row,
            aligned,
            unattached,
            attached,
            held,
            source,
            located: located.map(|(.., at)| at),
        });
    }
    let width = if !facts.has_paths && parts.iter().any(|p| p.in_row) {
        let w = keep_if_same(pen + right, layer.width);
        if !in_range(w) {
            return Err(bad());
        }
        Some(w)
    } else {
        None
    };
    Ok(Some(Run { plan: LayerPlan { parts, width }, chains, joined_on, lets_go }))
}

/// The plain anchors stored on `layer` itself, by name.
fn own_anchors(layer: &Layer) -> Cluster {
    let plain = layer.anchors.iter().filter(|a| !a.name.starts_with('_') && a.x.is_finite() && a.y.is_finite());
    plain.map(|a| (a.name.clone(), Target { at: Point::new(a.x, a.y), by: None })).collect()
}

/// What a component attaches to: among the components before it, else on the layer's own drawing, which the first `drawn`
/// of `clusters` stands for. Gives what [`find_among`] does.
fn find_target(local: &[(String, Point)], attr: Option<&str>, clusters: &[Cluster], drawn: usize) -> Option<(usize, Point, Target, String)> {
    let (drawing, parts) = clusters.split_at_checked(drawn)?;
    let among_parts = find_among(local, attr, parts).map(|(at, own, target, name)| (at.saturating_add(drawn), own, target, name));
    among_parts.or_else(|| find_among(local, attr, drawing))
}

/// The anchor a component attaches to: (cluster index, the component's own underscore anchor
/// with its transform's linear part applied, the target, its name).
fn find_among(local: &[(String, Point)], attr: Option<&str>, clusters: &[Cluster]) -> Option<(usize, Point, Target, String)> {
    let current_at = clusters.len().checked_sub(1)?;
    let current = clusters.get(current_at)?;
    let own = |name: &str| local.iter().find(|(n, _)| n.strip_prefix('_') == Some(name)).map(|(_, p)| *p);
    if let Some(attr) = attr.filter(|a| !a.is_empty()) {
        let plain = attr.split(['_', '.']).next().unwrap_or(attr);
        if let Some(mine) = own(plain).or_else(|| own(attr)) {
            if let Some(t) = current.get(attr) {
                return Some((current_at, mine, *t, attr.to_string()));
            }
            if let Some((n, t)) = ligature_part(attr, plain).and_then(|n| clusters.get(n).and_then(|c| c.get(plain)).map(|t| (n, *t))) {
                return Some((n, mine, t, plain.to_string()));
            }
            if let Some(t) = current.get(plain) {
                return Some((current_at, mine, *t, plain.to_string()));
            }
        }
    }
    local.iter().find_map(|(name, p)| {
        let wanted = name.strip_prefix('_').filter(|w| !w.is_empty())?;
        current.get(wanted).map(|t| (current_at, *p, *t, wanted.to_string()))
    })
}

/// Whether a component's anchors make it a mark: it has an underscore anchor to attach with.
fn is_mark(local: &[(String, Point)]) -> bool {
    local.iter().any(|(n, _)| n.len() > 1 && n.starts_with('_'))
}

/// The cluster index a numbered ligature anchor names: `top_2` with plain name `top` → 1.
fn ligature_part(attr: &str, plain: &str) -> Option<usize> {
    let digits = attr.strip_prefix(plain)?.strip_prefix('_')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<usize>().ok()?.checked_sub(1)
}

/// `_top` or `_bottom` for an attaching anchor whose longer name holds that word. A mark flipped from `_UCtop` hangs at
/// `bottom` on a base without `UCbottom`; its swapped name, listed first, still wins.
pub(crate) fn plain_side(name: &str) -> Option<&'static str> {
    let rest = name.strip_prefix('_')?;
    [("top", "_top"), ("bottom", "_bottom")].into_iter().find(|(word, _)| rest != *word && rest.contains(word)).map(|(_, plain)| plain)
}

/// `name` with the side words swapped that a flip exchanges: `top`/`bottom` for a vertical one,
/// `left`/`right` and `entry`/`exit` for a horizontal one.
pub(crate) fn swap_names(name: &str, flip_x: bool, flip_y: bool) -> String {
    const VERTICAL: [(&str, &str); 2] = [("top", "bottom"), ("bottom", "top")];
    const HORIZONTAL: [(&str, &str); 4] = [("left", "right"), ("right", "left"), ("entry", "exit"), ("exit", "entry")];
    if !flip_x && !flip_y {
        return name.to_string();
    }
    let pairs: Vec<(&str, &str)> = VERTICAL.iter().filter(|_| flip_y).chain(HORIZONTAL.iter().filter(|_| flip_x)).copied().collect();
    let mut out = String::with_capacity(name.len() + 3);
    let mut rest = name;
    while !rest.is_empty() {
        if let Some((from, to)) = pairs.iter().find(|(from, _)| rest.starts_with(from)) {
            out.push_str(to);
            rest = rest.get(from.len()..).unwrap_or("");
        } else {
            let mut chars = rest.chars();
            if let Some(ch) = chars.next() {
                out.push(ch);
            }
            rest = chars.as_str();
        }
    }
    out
}

/// The name the anchor `name` of the component `c`'s glyph has where the component is placed: the
/// side words swapped by its flips, as alignment reads it.
pub fn placed_anchor_name(c: &Component, name: &str) -> String {
    let [a, _, _, d, ..] = c.affine().as_coeffs();
    swap_names(name, a < 0.0, d < 0.0)
}

/// `t` with its offset set to (`x`, `y`): scale, rotation, flip and slant stay.
pub fn with_translation(t: &Transform, x: f64, y: f64) -> Transform {
    match *t {
        Transform::Decomposed { scale, angle, slant, .. } => Transform::Decomposed { pos: (x, y), scale, angle, slant },
        Transform::Matrix([a, b, c, d, _, _]) => Transform::Matrix([a, b, c, d, x, y]),
    }
}

fn keep_if_same(computed: f64, stored: f64) -> f64 {
    if (computed - stored).abs() <= SAME { stored } else { computed }
}

pub(crate) fn in_range(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_COORDINATE
}
