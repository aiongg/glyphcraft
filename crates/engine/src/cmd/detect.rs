//! Detect Composites and Detect Component, on `glyphcraft_pathops::matcher` (M13.15). Rows:
//! `font.detectComposites`, `path.detectComponent` (`spec/inventory/90-secondary.toml`).
//!
//! A base glyph is one whose layer (the same layer id as the target's) holds closed paths and no
//! components, and no corner components or other attachments, which draw more than the paths. Its
//! outline is matched against the target layer's closed, unlocked paths up to
//! translation (and mirroring with `flips`); the matched paths are replaced by a component of
//! the base glyph where the first of them was. Other paths, components, anchors and hints stay;
//! hints on replaced paths go.
//!
//! A new component keeps the default automatic alignment where aligning puts it where the outline
//! was (within the tolerance) and leaves the width as it is; alignment is turned off on the
//! components it would move, and on all new components of a layer whose width it would change.
//!
//! Detect Composites works across the font without comparing every glyph with every other: base
//! outlines are indexed by the signature of their largest contour, and a target only tries the
//! bases whose contour signatures it holds. Bases are tried from the largest (most nodes) down,
//! and a base must come strictly before its target in the order of [`Rank`] (nodes, combining
//! marks first, fewer suffixes first, glyph order), so the components made in one run can never
//! form a cycle.
//!
//! The base choice follows how composites are usually built: of glyphs with the same outline, a
//! combining mark (not an enclosing one) is the base of the others; a glyph detected as a
//! composite of two or more glyphs serves as a base only for a glyph whose whole outline it is,
//! or when it is a combining mark or a mark by the glyph database (a stacked mark), or a letter
//! and marks the glyph database does not decompose (`i`); of bases with the same outline
//! matching the same paths, [`preference`] picks one, from the glyph database's recipe for the
//! glyph, anchors, name relations and position. Paths that no whole base matches are searched
//! for a base and an attachment merged into one outline by overlap removal ([`fused`]). Whether
//! a base is a composite is worked out once per run, when a glyph needs it. All the work of one
//! run is capped by [`MAX_DETECT_WORK`].

use std::cell::{OnceCell, RefCell};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use glyphcraft_components::AnchorCache;
use glyphcraft_components::compose;
use glyphcraft_geom::{Affine, Point, Vec2};
use glyphcraft_model::glyphdata::{Case, Category, GlyphData, Info, SubCategory};
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, Node, NodeKind, Path, Shape, Transform};
use glyphcraft_pathops::matcher::{
    JOIN_SLACK, MAX_PATTERN_NODES, Match, MatchOptions, Signature, coinciding, fused_fits, match_outline_within, partial_offset, signature,
};
use glyphcraft_pathops::{Contour, Node as PNode, NodeKind as PKind};
use serde_json::{Value, json};

use super::common::{Outcome, grid};
use super::shared::hint_shapes;
use super::*;
use crate::params::{MAX_TARGETS, Params, TargetKind, Targets, kind};

/// The largest `tolerance` accepted, in font units.
pub const MAX_DETECT_TOLERANCE: f64 = 10.0;
/// Node comparisons one Detect Composites or Detect Component run may make; past it the run
/// stops and says so.
pub const MAX_DETECT_WORK: usize = 200_000_000;
/// Alignment passes per layer before the new components that still move are all left unaligned.
const MAX_ALIGN_PASSES: usize = 8;
/// Distance slack for floating-point noise.
const EPSILON: f64 = 1e-9;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.detectComposites",
            "Detect Composites",
            ["Font"],
            None,
            "{glyphs?: [names] (default: every glyph), layer?: id or layers?: [ids] (default: every master layer), tolerance?: number (font units, 0 to 10, default 0.5), flips?: bool (default false: translation only)} in each layer, replace every group of closed, unlocked paths that repeats the whole outline of another glyph's layer with the same id (closed paths, no components, no corner components or other attachments) by a component of that glyph; paths that hold attachments stay. Bases are tried from the largest down; a base must have fewer nodes than the glyph, or as many and be a combining mark (`…comb` or `…cmb`) where the glyph is not, or have fewer suffixes, or come earlier in the font. An enclosing mark (`enclosingcirclecomb`) does not count as a combining mark. A glyph that holds two or more other glyphs' outlines itself is a base only for a glyph whose whole outline it is, unless it is a mark, or a letter with marks that the glyph database does not decompose (`i`). Of bases with the same outline, in order: one that is not a copy of a basic Latin letter among them, nor the original of such a copy (`A` rather than `Alpha`, in either font order); one whose attaching anchor (`_bottom`) meets the anchor of that name of a component already placed, then one with attaching anchors whose names no component placed so far has; one whose code point is in the glyph's canonical decomposition, or that the glyph database's recipe names; the one whose name spells more of the glyph's name (`sub` read as `below`); one that is not a mark whose attaching anchors' names those components have only in other places; one whose suffix gives it the glyph's case (`.uc`, `.case` and `.tonos` upper, `.lc` lower, `.sc`, `.c2sc` and `.smcp` small capitals), and not one of another case; one with fewer suffixes the glyph lacks; a combining mark; the one drawn closest to where the glyph has it. With `flips`, mirrored and half-turned copies are found too. Paths no whole base matches are searched for a base and an attachment that overlap removal merged into one outline (an ogonek, a cedilla, a bar across a stem): the base is one the glyph database's recipe names or a letter whose name starts the glyph's name (`L` in `Lslash`), placed where most of its nodes kept their places; the attachment is any earlier-ranked glyph that, filled with the base, draws those paths within the tolerance (one more unit at the joins); translations only. A component's offset is rounded to the font's grid when the match still holds. New components keep automatic alignment where aligning leaves them and the width in place (within the tolerance); it is turned off on the others. Locked glyphs are skipped and listed; master layers that end up with different components are named in `warnings`. Past the work limit the run stops, keeps what it found and says so in `stopped` → {glyphs: [names], components: number, skipped: [{glyph, layer?, reason}], warnings: [string], stopped: string | null}",
            has_doc,
            detect_composites
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "path.detectComponent",
            "Detect Component",
            ["Path", "Convert"],
            None,
            "{glyph: name, layer?: id, shapes?: [indices] (`paths` is accepted in place of `shapes`; default: every path of the layer), tolerance?: number (0 to 10, default 0.5), flips?: bool} find the first glyph, in font order, whose layer with the same id has closed paths only and whose whole outline equals the chosen paths after a translation (or a flip with `flips`), and replace the chosen paths by a component of it where the first of them was. The component keeps automatic alignment unless aligning would move it or change the width. A chosen shape that is not a closed, unlocked path without corner components or other attachments, or no such glyph, is an error → {glyph, layer, component: name, transform: [xx, yx, xy, yy, dx, dy], selection: {glyph, layer, shapes}}",
            has_doc,
            detect_component
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes])
        .context(&["canvas"]),
    ]
}

// ── Outlines ────────────────────────────────────────────────────────────────────────────────────

fn pkind(k: NodeKind) -> PKind {
    match k {
        NodeKind::Line => PKind::Line,
        NodeKind::Curve => PKind::Curve,
        NodeKind::QCurve => PKind::QCurve,
        NodeKind::OffCurve => PKind::OffCurve,
    }
}

pub(super) fn contour(path: &Path) -> Contour {
    Contour::new(
        path.closed,
        path.nodes.iter().map(|n: &Node| PNode { point: Point::new(n.x, n.y), kind: pkind(n.kind), smooth: n.smooth, tag: None }).collect(),
    )
}

/// Where a glyph stands in the order that keeps one run free of cycles: a base must come
/// strictly before the glyph it is found in. Fewer nodes first; among as many nodes, a
/// combining mark ([`is_comb`]) before other glyphs, a name with fewer suffixes before one with
/// more (`colon` before `colon.tf`), then the font's order. So of two glyphs with the same
/// outline, `acute` becomes a component of `acutecomb` and `colon.tf` of `colon`.
type Rank = (usize, bool, usize, usize);

fn rank(data: &GlyphData, name: &str, nodes: usize, order: usize) -> Rank {
    (nodes, !is_comb(data, name), name.matches('.').count(), order)
}

/// The name without its suffixes.
fn stem(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// A combining mark by name: the part before the first suffix ends in `comb` or `cmb`
/// (`perispomenigreekcmb`), and the glyph database does not call it an enclosing mark
/// (`enclosingcirclecomb` is usually a copy of the spacing symbol, `largeCircle`, and
/// composites use the symbol).
fn is_comb(data: &GlyphData, name: &str) -> bool {
    let stem = stem(name);
    (stem.ends_with("comb") || stem.ends_with("cmb")) && data.lookup(stem, &[]).sub_category.is_none_or(|s| s.value != SubCategory::Enclosing)
}

/// The case a suffix gives a glyph: `.uc`, `.case` and `.tonos` (a Greek accent drawn for the
/// left of a capital) upper, `.lc` lower, `.sc`, `.c2sc` and `.smcp` small capitals.
fn suffix_case(name: &str) -> Option<Case> {
    name.split('.').skip(1).find_map(|suffix| match suffix {
        "uc" | "case" | "tonos" => Some(Case::Upper),
        "lc" => Some(Case::Lower),
        "sc" | "c2sc" | "smcp" => Some(Case::SmallCaps),
        _ => None,
    })
}

/// The suffixes of `name`, each once with how often it comes.
fn suffix_counts(name: &str) -> Vec<(&str, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for suffix in name.split('.').skip(1) {
        *counts.entry(suffix).or_default() += 1;
    }
    counts.into_iter().collect()
}

/// Components a base must hold itself before it stops serving as part of a larger glyph.
const COMPOSITE_PARTS: usize = 2;

/// A glyph whose outline can become a component.
struct Base<'f> {
    name: &'f str,
    /// Position in the font's glyph order.
    order: usize,
    layer: &'f Layer,
    contours: Vec<Contour>,
    /// The same number for every base with these very contours: they match the same paths.
    outline: usize,
    nodes: usize,
    /// The signature of every contour, sorted.
    sigs: Vec<Signature>,
    /// [`suffix_counts`] of the name.
    suffixes: Vec<(&'f str, usize)>,
    comb: bool,
    /// The glyph database calls it a mark (a spacing one such as `psilivaria` too).
    mark: bool,
    case: Option<Case>,
    /// A suffix gives `case` ([`suffix_case`]), not the glyph database.
    case_by_suffix: bool,
    unicodes: &'f [u32],
    /// The glyph database gives the glyph a canonical decomposition.
    decomposes: bool,
    rank: Rank,
}

/// The shapes of `layer` that corner components, cap components, segment components or brushes sit
/// on: they draw more than their nodes say, so their outline is no other glyph's.
pub(super) fn dressed(layer: &Layer) -> HashSet<usize> {
    let hints = layer.info.hints.iter();
    hints.filter(|h| glyphcraft_model::corner::is_corner(h) || glyphcraft_model::attach::is_attachment(h)).flat_map(hint_shapes).collect()
}

/// The layer of a glyph as a base outline: closed, non-empty paths, no components and nothing
/// attached to the paths ([`dressed`]).
pub(super) fn base_outline(layer: &Layer) -> Option<(Vec<Contour>, usize)> {
    if !dressed(layer).is_empty() {
        return None;
    }
    let mut contours = Vec::new();
    let mut nodes = 0usize;
    for shape in &layer.shapes {
        match shape {
            Shape::Path(p) if p.closed && !p.nodes.is_empty() => {
                nodes = nodes.saturating_add(p.nodes.len());
                contours.push(contour(p));
            }
            Shape::Path(_) | Shape::Component(_) => return None,
            Shape::Image(_) | Shape::Raw(_) => {}
        }
    }
    (!contours.is_empty() && nodes <= MAX_PATTERN_NODES).then_some((contours, nodes))
}

fn sorted_sigs(contours: &[Contour]) -> Vec<Signature> {
    let mut sigs: Vec<Signature> = contours.iter().map(signature).collect();
    sigs.sort();
    sigs
}

/// What the matcher reads of a contour: whether it is closed, and each node's position and kind.
type OutlineKey = Vec<(bool, Vec<(u64, u64, PKind)>)>;

fn outline_key(contours: &[Contour]) -> OutlineKey {
    contours.iter().map(|c| (c.closed, c.nodes.iter().map(|n| (n.point.x.to_bits(), n.point.y.to_bits(), n.kind)).collect())).collect()
}

/// The signature of the contour the matcher places first: the one with the most nodes.
fn key_sig(contours: &[Contour]) -> Option<Signature> {
    let (_, c) = contours.iter().enumerate().max_by_key(|(i, c)| (c.nodes.len(), Reverse(*i)))?;
    Some(signature(c))
}

/// Every base outline for one layer id, indexed by the signature of its largest contour, with
/// what detection made of each base's own layer once a run needed it.
struct Bases<'f> {
    font: &'f Font,
    data: &'f GlyphData,
    list: Vec<Base<'f>>,
    by_key: HashMap<Signature, Vec<usize>>,
    by_name: HashMap<&'f str, usize>,
    by_unicode: HashMap<u32, Vec<usize>>,
    /// The bases' contour edges, built when a fused attachment is first looked for.
    edges: OnceCell<EdgeIndex>,
    /// How many components detection finds in each base's own layer, once worked out.
    parts: Vec<Option<usize>>,
    /// What detection made of each base's own layer, once worked out.
    found: Vec<Option<Detected>>,
    /// The bases [`Bases::composite_for`] was asked about before they were worked out. What was decided meanwhile does
    /// not count: whether another glyph was searched before must not matter.
    asked: RefCell<BTreeSet<usize>>,
}

impl<'f> Bases<'f> {
    fn new(font: &'f Font, data: &'f GlyphData, id: &str) -> Self {
        let mut list = Vec::new();
        let mut by_key: HashMap<Signature, Vec<usize>> = HashMap::new();
        let mut by_name: HashMap<&'f str, usize> = HashMap::new();
        let mut by_unicode: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut outlines: HashMap<OutlineKey, usize> = HashMap::new();
        for (order, g) in font.glyphs.iter().enumerate() {
            let Some(layer) = g.layers.iter().find(|l| l.id == id) else { continue };
            let Some((contours, nodes)) = base_outline(layer) else { continue };
            let Some(key) = key_sig(&contours) else { continue };
            by_key.entry(key).or_default().push(list.len());
            by_name.entry(g.name.as_str()).or_insert(list.len());
            for &u in &g.unicodes {
                by_unicode.entry(u).or_default().push(list.len());
            }
            let name = g.name.as_str();
            let unicodes = g.unicodes.as_slice();
            let info = data.lookup(name, unicodes);
            let by_suffix = suffix_case(name);
            let next = outlines.len();
            let outline = *outlines.entry(outline_key(&contours)).or_insert(next);
            list.push(Base {
                name,
                order,
                layer,
                sigs: sorted_sigs(&contours),
                contours,
                outline,
                suffixes: suffix_counts(name),
                nodes,
                comb: is_comb(data, name),
                mark: info.category.as_ref().is_some_and(|c| c.value == Category::Mark),
                case: by_suffix.or(info.case.as_ref().map(|c| c.value)),
                case_by_suffix: by_suffix.is_some(),
                unicodes,
                decomposes: decomposition(data, name, unicodes, &info, true).is_some(),
                rank: rank(data, name, nodes, order),
            });
        }
        let (parts, found) = (vec![None; list.len()], (0..list.len()).map(|_| None).collect());
        Self { font, data, list, by_key, by_name, by_unicode, edges: OnceCell::new(), parts, found, asked: RefCell::default() }
    }

    /// Whether base `b` holds at least [`COMPOSITE_PARTS`] components itself, so it does not
    /// stand for part of a glyph with `nodes` nodes. A combining mark or a mark by the glyph
    /// database stays a base (a stacked mark such as `circumflexacutecomb` is often made of
    /// other marks), and so does a glyph whose whole outline the base is, and one made of marks
    /// and other glyphs that the glyph database does not decompose (`i` of `idotless` and
    /// `dotaccentcomb` in `tworoman`; `Abreve` decomposes and is not used in `Abrevedotbelow`).
    /// A base that is not worked out yet is noted in [`Bases::asked`].
    fn composite_for(&self, b: usize, nodes: usize) -> bool {
        let Some(base) = self.list.get(b) else { return false };
        if base.nodes >= nodes || base.comb || base.mark {
            return false;
        }
        let Some(parts) = self.parts.get(b).copied().flatten() else {
            self.asked.borrow_mut().insert(b);
            return false;
        };
        parts >= COMPOSITE_PARTS && !self.undecomposed_with_mark(b)
    }

    /// Whether a base has to be worked out before anything can be decided.
    fn waits(&self) -> bool {
        !self.asked.borrow().is_empty()
    }

    /// The glyph whose whole outline detection found base `b`'s own layer to be, if any.
    fn copy_of(&self, b: usize) -> Option<&str> {
        let Some(Some(found)) = self.found.get(b) else { return None };
        let whole = !found.layer.shapes.iter().any(|s| matches!(s, Shape::Path(_)));
        match found.components.as_slice() {
            [only] if whole => Some(only.as_str()),
            _ => None,
        }
    }

    /// Which of `twins`, bases with the same outline, lose to a basic Latin letter among them:
    /// those that are not one themselves where detection found either one to be a copy of the
    /// other (`Alpha` beside `A`, whichever comes first in the font).
    fn latin_copies(&self, twins: &[&Base]) -> Vec<bool> {
        let letters: Vec<&str> = twins.iter().map(|t| t.name).filter(|n| latin_letter(n)).collect();
        let copy_of = |name: &str| self.by_name.get(name).and_then(|&b| self.copy_of(b));
        twins.iter().map(|t| !latin_letter(t.name) && letters.iter().any(|&l| copy_of(t.name) == Some(l) || copy_of(l) == Some(t.name))).collect()
    }

    /// Whether detection found a mark among the components of base `b`'s own layer and the glyph
    /// database gives `b` no canonical decomposition; for a whole copy of another glyph, that
    /// glyph decides when `b` holds no mark itself (`icyr`, a copy of `i`, holds the dot of `i`;
    /// a copy of `Abreve` decomposes as `Abreve` does).
    fn undecomposed_with_mark(&self, b: usize) -> bool {
        let mut b = b;
        // A copy ranks after its original, so the chain ends; the bound only guards it.
        for _ in 0..self.list.len() {
            let (Some(base), Some(Some(found))) = (self.list.get(b), self.found.get(b)) else { return false };
            if base.decomposes {
                return false;
            }
            if found.components.iter().any(|c| self.by_name.get(c.as_str()).and_then(|&i| self.list.get(i)).is_some_and(|p| p.comb || p.mark)) {
                return true;
            }
            match self.copy_of(b).and_then(|n| self.by_name.get(n)) {
                Some(&a) => b = a,
                None => return false,
            }
        }
        false
    }

    /// How many components count for a base whose own layer detection made `found`: a base
    /// that is one other glyph's whole outline counts as that glyph does (at least one), so a
    /// copy of a composite is a composite too.
    fn parts_of(&self, found: Option<&Detected>) -> usize {
        let Some(d) = found else { return 0 };
        let whole = !d.layer.shapes.iter().any(|s| matches!(s, Shape::Path(_)));
        match d.components.as_slice() {
            [only] if whole => self.by_name.get(only.as_str()).and_then(|&a| self.parts.get(a).copied().flatten()).unwrap_or(0).max(1),
            list => list.len(),
        }
    }
}

/// Whether a run must know if `base` is a composite before it may use it in a glyph with
/// `nodes` nodes: for [`Bases::composite_for`], and for [`Bases::parts_of`] when the glyph is
/// a copy of the base.
fn needs_parts(base: &Base, nodes: usize) -> bool {
    base.nodes <= nodes && !base.comb
}

/// Whether `name` is one basic Latin letter (`A`).
fn latin_letter(name: &str) -> bool {
    name.len() == 1 && name.bytes().all(|c| c.is_ascii_alphabetic())
}

/// Whether every signature of `small` (sorted) is in `big` (sorted), counting repeats.
fn sub_multiset(small: &[Signature], big: &[Signature]) -> bool {
    let mut it = big.iter();
    small.iter().all(|s| it.by_ref().any(|b| b == s))
}

/// How much of the target's name (without suffixes) the base glyph's name spells: the length
/// of the base's name without suffixes and `comb` (or `cmb`) when the target's name holds it,
/// reading `sub` as `below` (`circumflexsubcomb` in `Dcircumflexbelow`), else 0. The longer
/// match wins, so `Dcircumflexbelow` takes `circumflexbelowcomb` rather than `circumflexcomb`.
fn named_len(base: &str, target: &str) -> usize {
    let stem = stem(base);
    let stem = stem.strip_suffix("comb").or_else(|| stem.strip_suffix("cmb")).unwrap_or(stem);
    let target = self::stem(target);
    if stem.is_empty() {
        0
    } else if stem.contains("sub") && target.contains(&stem.replace("sub", "below")) {
        stem.len() + 2
    } else if target.contains(stem) {
        stem.len()
    } else {
        0
    }
}

// ── Placing components ──────────────────────────────────────────────────────────────────────────

/// The match's transform with its offset rounded to `grid` when every pattern node then still
/// has a node of its target contour within the tolerance.
pub(super) fn rounded(m: &Match, pattern: &[Contour], target: &[Contour], grid: f64, tol: f64, work: &mut usize) -> Affine {
    if grid <= 0.0 || !grid.is_finite() {
        return m.transform;
    }
    let [a, b, c, d, e, f] = m.transform.as_coeffs();
    let r = Affine::new([a, b, c, d, (e / grid).round() * grid, (f / grid).round() * grid]);
    if r == m.transform {
        return m.transform;
    }
    for (pc, run) in pattern.iter().zip(&m.runs) {
        let Some(tc) = target.get(run.contour) else { return m.transform };
        let cost = pc.nodes.len().saturating_mul(tc.nodes.len());
        if *work < cost {
            return m.transform;
        }
        *work -= cost;
        let holds = pc.nodes.iter().all(|n| {
            let q = r * n.point;
            tc.nodes.iter().any(|t| (t.point - q).hypot() <= tol + EPSILON)
        });
        if !holds {
            return m.transform;
        }
    }
    r
}

/// A component of `glyph` placed by `affine`: a plain offset, an offset with a mirroring scale,
/// or a matrix, with the default automatic alignment ([`settle_alignment`] decides).
pub(super) fn component(glyph: &str, affine: Affine) -> Component {
    let [a, b, c, d, e, f] = affine.as_coeffs();
    let mut out = Component::new(glyph, e, f);
    if (a, b, c, d) != (1.0, 0.0, 0.0, 1.0) {
        out.transform = if b == 0.0 && c == 0.0 && a.abs() == 1.0 && d.abs() == 1.0 {
            Transform::Decomposed { pos: (e, f), scale: (a, d), angle: 0.0, slant: (0.0, 0.0) }
        } else {
            Transform::Matrix([a, b, c, d, e, f])
        };
    }
    out
}

/// Turns automatic alignment off on the components at `created` (shape indices of `layer`) that
/// alignment would move by more than `tol`, and on all of them when it would change the width by
/// more than `tol` or cannot place them. A component turned off can change where the others go,
/// so the check repeats until nothing moves.
pub(super) fn settle_alignment(font: &Font, glyph: &Glyph, layer: &mut Layer, created: &[usize], tol: f64, cache: &mut AnchorCache) {
    let disable = |layer: &mut Layer, i: usize| {
        if let Some(Shape::Component(c)) = layer.shapes.get_mut(i) {
            c.info.alignment = Alignment::Disabled;
        }
    };
    let offset = |shapes: &[Shape], i: usize| match shapes.get(i) {
        Some(Shape::Component(c)) => {
            let [.., e, f] = c.affine().as_coeffs();
            Some(Point::new(e, f))
        }
        _ => None,
    };
    for _ in 0..MAX_ALIGN_PASSES {
        let aligned = match glyphcraft_components::align::align_layer_cached(font, glyph, layer, cache) {
            Ok(Some(aligned)) => aligned,
            Ok(None) => return,
            Err(_) => break,
        };
        let moved: Vec<usize> = created
            .iter()
            .copied()
            .filter(|&i| {
                let on = matches!(layer.shapes.get(i), Some(Shape::Component(c)) if c.info.alignment != Alignment::Disabled);
                on && offset(&layer.shapes, i).zip(offset(&aligned.shapes, i)).is_some_and(|(was, now)| (now - was).hypot() > tol + EPSILON)
            })
            .collect();
        if moved.is_empty() {
            if (aligned.width - layer.width).abs() <= tol + EPSILON {
                return;
            }
            break;
        }
        for i in moved {
            disable(layer, i);
        }
    }
    for &i in created {
        disable(layer, i);
    }
}

<<<<<<< HEAD
/// `layer` with the paths of each entry replaced by its component, which takes
/// the place of the first of them (entries sharing a first path keep their order there). Also returns the new index of each
/// component, in entry order.
fn replace_paths(layer: &Layer, entries: &[(Vec<usize>, Component)]) -> (Layer, Vec<usize>) {
||||||| merged common ancestors
/// `layer` (of glyph `glyph`) with the paths of each entry replaced by its component, which takes
/// the place of the first of them (entries sharing a first path keep their order there), and its hints kept on their nodes ([`renumber_hints`]): a
/// PostScript end on a replaced path becomes a number, a TrueType instruction or corner component
/// on one is removed and reported. Also returns the new index of each component, in entry order,
/// and the renumbered layer side for the session's hint upkeep to leave alone.
fn replace_paths(layer: &Layer, glyph: &str, entries: &[(Vec<usize>, Component)]) -> (Layer, Vec<usize>, Renumbered) {
=======
/// `layer` (of glyph `glyph`) with the paths of each entry replaced by its component, which takes
/// the place of the first of them (entries sharing a first path keep their order there), and its hints kept on their nodes ([`renumber_hints`]): a
/// PostScript end on a replaced path becomes a number, a TrueType instruction or corner component
/// on one is removed and reported. Also returns the new index of each component, in entry order,
/// and the renumbered layer side for the session's hint upkeep to leave alone.
pub(super) fn replace_paths(layer: &Layer, glyph: &str, entries: &[(Vec<usize>, Component)]) -> (Layer, Vec<usize>, Renumbered) {
>>>>>>> e40686b
    let mut at_first: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut gone: HashSet<usize> = HashSet::new();
    for (e, (shapes, _)) in entries.iter().enumerate() {
        if let Some(first) = shapes.iter().min() {
            at_first.entry(*first).or_default().push(e);
        }
        gone.extend(shapes.iter().copied());
    }
    let mut shapes = Vec::with_capacity(layer.shapes.len());
    let mut placed = vec![0usize; entries.len()];
    for (i, shape) in layer.shapes.iter().enumerate() {
        for &e in at_first.get(&i).map_or(&[][..], Vec::as_slice) {
            let Some((_, c)) = entries.get(e) else { continue };
            if let Some(slot) = placed.get_mut(e) {
                *slot = shapes.len();
            }
            shapes.push(Shape::Component(c.clone()));
        }
        if !gone.contains(&i) {
            shapes.push(shape.clone());
        }
    }
    let mut out = layer.clone();
    out.shapes = shapes;
    (out, placed)
}

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

fn match_options(p: &Params) -> Result<MatchOptions> {
    let tolerance = p.opt_f64("tolerance")?.unwrap_or(0.5);
    if !(0.0..=MAX_DETECT_TOLERANCE).contains(&tolerance) {
        return Err(p.bad(format!("`tolerance` must be from 0 to {MAX_DETECT_TOLERANCE}, got {tolerance}")));
    }
    Ok(MatchOptions { tolerance, flips: p.bool_or("flips", false)?, ..MatchOptions::default() })
}

/// A list of shape indices under `key`, repeats dropped; `None` when absent.
fn indices(p: &Params, key: &str) -> Result<Option<Vec<usize>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() > MAX_TARGETS {
        return Err(p.bad(format!("`{key}` holds {} entries; at most {MAX_TARGETS} are allowed", list.len())));
    }
    let mut out: Vec<usize> = Vec::with_capacity(list.len());
    for v in list {
        let i = v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| p.bad(format!("`{key}` must hold indices (whole numbers from 0), found {} ({v})", kind(v))))?;
        if !out.contains(&i) {
            out.push(i);
        }
    }
    Ok(Some(out))
}

/// `layers`, or `layer`, or every master's id.
fn layer_ids(p: &Params, font: &Font) -> Result<Vec<String>> {
    match (p.opt_str("layer")?, p.opt_strings("layers")?) {
        (Some(_), Some(_)) => Err(p.bad("give `layer` or `layers`, not both")),
        (Some(id), None) => {
            super::shared::check_layer_ids(p, font, &[id])?;
            Ok(vec![id.to_string()])
        }
        (None, Some(ids)) => {
            super::shared::check_layer_ids(p, font, &ids)?;
            if ids.len() > MAX_TARGETS {
                return Err(p.bad(format!("`layers` holds {} ids; at most {MAX_TARGETS} are allowed", ids.len())));
            }
            let mut out: Vec<String> = Vec::new();
            for id in ids {
                if !out.iter().any(|o| o == id) {
                    out.push(id.to_string());
                }
            }
            if out.is_empty() {
                return Err(p.bad("`layers` is empty"));
            }
            Ok(out)
        }
        (None, None) => Ok(font.masters.iter().map(|m| m.id.clone()).collect()),
    }
}

// ── Detect Composites ───────────────────────────────────────────────────────────────────────────

/// What detection made of one target layer.
#[derive(Clone)]
struct Detected {
    layer: Layer,
    components: Vec<String>,
    /// Shape indices of the new components in `layer`.
    created: Vec<usize>,
}

/// Takes `units` from `work`; when it holds fewer, empties it and returns false.
fn spend(work: &mut usize, units: usize) -> bool {
    match work.checked_sub(units) {
        Some(left) => {
            *work = left;
            true
        }
        None => {
            *work = 0;
            false
        }
    }
}

/// The closed, unlocked paths of a target layer with nothing attached, and the bases that may stand in them.
struct Target {
    /// Shape index of each contour.
    slots: Vec<usize>,
    contours: Vec<Contour>,
    nodes: usize,
    /// The glyph's own [`Rank`].
    rank: Rank,
    /// Indices into [`Bases::list`].
    candidates: Vec<usize>,
}

/// The paths of `layer` of glyph `name` (at `order`) to look in, and the bases whose contour
/// signatures they hold that come before the glyph ([`Rank`]); `None` when there is nothing
/// to look in or the work ran out.
fn target(layer: &Layer, name: &str, order: usize, bases: &Bases, work: &mut usize) -> Option<Target> {
    let mut slots = Vec::new();
    let mut contours = Vec::new();
    let dressed = dressed(layer);
    for (i, shape) in layer.shapes.iter().enumerate() {
        if let Shape::Path(p) = shape
            && p.closed
            && !p.nodes.is_empty()
            && !p.info.locked
            && !dressed.contains(&i)
        {
            slots.push(i);
            contours.push(contour(p));
        }
    }
    if contours.is_empty() {
        return None;
    }
    let nodes: usize = contours.iter().map(|c| c.nodes.len()).sum();
    let own = rank(bases.data, name, nodes, order);
    let sigs = sorted_sigs(&contours);
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for sig in &sigs {
        if !seen.insert(*sig) {
            continue;
        }
        for &b in bases.by_key.get(sig).map_or(&[][..], Vec::as_slice) {
            // Glyphs sharing a key signature are each looked at once per layer: charged, so many
            // of them in many layers reach the work limit instead of running on.
            if !spend(work, 1usize.saturating_add(sigs.len())) {
                return None;
            }
            let Some(base) = bases.list.get(b) else { continue };
            if base.name != name && base.rank < own && sub_multiset(&base.sigs, &sigs) {
                candidates.push(b);
            }
        }
    }
    Some(Target { slots, contours, nodes, rank: own, candidates })
}

/// The candidates of `t` whose composite status is not known yet but needed.
fn unknown_parts(t: &Target, bases: &Bases) -> Vec<usize> {
    t.candidates
        .iter()
        .copied()
        .filter(|&b| bases.list.get(b).is_some_and(|base| needs_parts(base, t.nodes)) && bases.parts.get(b).is_some_and(Option::is_none))
        .collect()
}

/// Works out what detection makes of the layers of the bases in `roots`, and of the bases they
/// need first, without recursion: a base is detected once every candidate whose composite
/// status it needs is known, and again for those only the search showed ([`Bases::asked`]). All of
/// them rank lower than the glyph that needs them, so this ends. Past the work
/// limit the remaining bases count as having no components.
fn work_out(bases: &mut Bases, roots: Vec<usize>, opts: &MatchOptions, grid: f64, work: &mut usize) {
    let mut stack = roots;
    let mut pending: HashMap<usize, Target> = HashMap::new();
    while let Some(&b) = stack.last() {
        if bases.parts.get(b).is_none_or(Option::is_some) {
            stack.pop();
            continue;
        }
        let Some((layer, name, order)) = bases.list.get(b).map(|base| (base.layer, base.name, base.order)) else {
            stack.pop();
            continue;
        };
        let t = match pending.remove(&b) {
            Some(t) => Some(t),
            None if *work > 0 => target(layer, name, order, bases, work),
            None => None,
        };
        let Some(t) = t else {
            if let Some(slot) = bases.parts.get_mut(b) {
                *slot = Some(0);
            }
            stack.pop();
            continue;
        };
        let unknown = unknown_parts(&t, bases);
        if unknown.is_empty() || !spend(work, unknown.len()) {
            let found = if *work > 0 { finish(layer, name, &t, bases, opts, grid, work) } else { None };
            let asked = bases.asked.take();
            if !asked.is_empty() && *work > 0 {
                pending.insert(b, t);
                stack.extend(asked);
                continue;
            }
            let count = bases.parts_of(found.as_ref());
            if let Some(slot) = bases.parts.get_mut(b) {
                *slot = Some(count);
            }
            if let Some(slot) = bases.found.get_mut(b) {
                *slot = found;
            }
            stack.pop();
        } else {
            pending.insert(b, t);
            stack.extend(unknown);
        }
    }
}

/// The full canonical decomposition the glyph database gives a glyph named `name` (looked up
/// as `info`) with `unicodes`: that of the code point the database gives it, else of any of its
/// own code points (fonts give alternates private-use ones), else, with `plain`, of its name
/// without suffixes.
fn decomposition(data: &GlyphData, name: &str, unicodes: &[u32], info: &Info, plain: bool) -> Option<Vec<u32>> {
    let own = info.unicode.as_ref().map(|u| u.value);
    own.and_then(|u| data.full_canonical_decomposition(u)).or_else(|| unicodes.iter().find_map(|&u| data.full_canonical_decomposition(u))).or_else(
        || plain.then(|| data.lookup(data.split_suffix(name).0, &[]).unicode).flatten().and_then(|u| data.full_canonical_decomposition(u.value)),
    )
}

/// What the glyph database says a target glyph is made of: the components it would build the
/// glyph from, and the code points of the glyph's canonical decomposition.
struct Recipe {
    names: Vec<String>,
    code_points: Vec<u32>,
    case: Option<Case>,
}

fn recipe(font: &Font, data: &GlyphData, name: &str) -> Recipe {
    let unicodes = font.glyph(name).map(|g| g.unicodes.as_slice()).unwrap_or_default();
    let info = data.lookup(name, unicodes);
    Recipe {
        names: compose::components_for(font, data, name).ok().flatten().unwrap_or_default(),
        code_points: decomposition(data, name, unicodes, &info, false).unwrap_or_default(),
        case: suffix_case(name).or(info.case.as_ref().map(|c| c.value)),
    }
}

impl Recipe {
    fn holds(&self, base: &Base) -> bool {
        self.names.iter().any(|n| n == base.name) || base.unicodes.iter().any(|u| self.code_points.contains(u))
    }
}

/// See [`preference`].
type Pref = (bool, u8, bool, Reverse<usize>, bool, u8, usize, bool, f64, Rank);

/// How the anchors of a base fit the components already placed in the glyph.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AnchorFit {
    /// An attaching anchor (`_top`) meets the anchor of that name (`top`) of a placed component.
    Meets,
    /// It has attaching anchors, and no placed component has an anchor of their names.
    Unmatched,
    /// It has no attaching anchor.
    Without,
    /// Placed components have anchors of its attaching anchors' names, all of them elsewhere: a
    /// mark that attaches above (`dotaccentcomb`) where the glyph has one below (`Adotbelow`).
    Elsewhere,
}

/// The [`AnchorFit`] of `base` placed at `at` among the components `placed` in the glyph; anchors
/// meet within the tolerance (at least one unit). Fonts build composites from the marks that attach.
fn anchor_fit(bases: &Bases, base: &Base, at: Vec2, placed: &[(Vec<usize>, Component)], tol: f64) -> AnchorFit {
    let limit = tol.max(1.0) + EPSILON;
    let (mut attaches, mut elsewhere) = (false, false);
    for a in &base.layer.anchors {
        let Some(want) = a.name.strip_prefix('_') else { continue };
        attaches = true;
        let mark = Point::new(at.x + a.x, at.y + a.y);
        for (_, c) in placed {
            let Some(other) = bases.by_name.get(c.glyph.as_str()).and_then(|&i| bases.list.get(i)) else { continue };
            let [.., e, f] = c.affine().as_coeffs();
            for b in other.layer.anchors.iter().filter(|b| b.name == want) {
                if (Point::new(e + b.x, f + b.y) - mark).hypot() <= limit {
                    return AnchorFit::Meets;
                }
                elsewhere = true;
            }
        }
    }
    match (attaches, elsewhere) {
        (false, _) => AnchorFit::Without,
        (true, false) => AnchorFit::Unmatched,
        (true, true) => AnchorFit::Elsewhere,
    }
}

/// How well a base that matched at offset `at` fits the glyph, among bases with the same
/// outline; smaller is better. In order: not `latin_copy` ([`Bases::latin_copies`]: fonts build
/// `Alphatonos` from `A`, not from `Alpha`, though the recipe and the name point at `Alpha`); the
/// [`anchor_fit`] (`anchors`), so a mark whose anchor attaches where the glyph has it wins, then
/// one whose attaching anchors no placed component answers; part of the glyph database's recipe
/// for the glyph ([`Recipe`]); the longer part of the glyph's name it spells ([`named_len`]); not
/// a mark that attaches [`AnchorFit::Elsewhere`] (below the recipe and the name, since a designer
/// may have moved the right mark by hand); of the glyph's case by a suffix, then of no other case, then of another (a
/// `.lc` mark in a lowercase glyph rather than a `.uc` one, `uni1FFE.tonos` in a capital rather
/// than `dasia`); fewer suffixes the glyph lacks (`one` rather than `one.tf` in `one.circled`;
/// `suffixes` are the glyph's); a combining mark; the shorter shift (the copy drawn where the
/// glyph uses it, such as `two.numr` in a fraction); [`Rank`].
fn preference(base: &Base, latin_copy: bool, anchors: AnchorFit, target: &str, suffixes: &HashSet<&str>, recipe: &Recipe, at: Vec2) -> Pref {
    // Only a suffix makes a base preferred for its case: by the glyph database alone, `macroncomb`
    // is lowercase and would beat `macronsubcomb` in `blinebelow`.
    let case_fit = match (base.case, recipe.case) {
        (Some(a), Some(b)) if a != b => 2,
        (Some(_), Some(_)) if base.case_by_suffix => 0,
        _ => 1,
    };
    let extra: usize = base.suffixes.iter().filter(|(s, _)| !suffixes.contains(s)).map(|(_, n)| n).sum();
    let attached = match anchors {
        AnchorFit::Meets => 0,
        AnchorFit::Unmatched => 1,
        AnchorFit::Without | AnchorFit::Elsewhere => 2,
    };
    let elsewhere = anchors == AnchorFit::Elsewhere;
    let named = Reverse(named_len(base.name, target));
    (latin_copy, attached, !recipe.holds(base), named, elsewhere, case_fit, extra, !base.comb, at.hypot().round(), base.rank)
}

fn pref_cmp(a: &Pref, b: &Pref) -> std::cmp::Ordering {
    a.0.cmp(&b.0)
        .then(a.1.cmp(&b.1))
        .then(a.2.cmp(&b.2))
        .then(a.3.cmp(&b.3))
        .then(a.4.cmp(&b.4))
        .then(a.5.cmp(&b.5))
        .then(a.6.cmp(&b.6))
        .then(a.7.cmp(&b.7))
        .then(a.8.total_cmp(&b.8))
        .then(a.9.cmp(&b.9))
}

fn better(a: &Pref, b: &Pref) -> bool {
    pref_cmp(a, b).is_lt()
}

/// The offset of a match's transform.
fn shift(m: &Match) -> Vec2 {
    let [.., e, f] = m.transform.as_coeffs();
    Vec2::new(e, f)
}

/// The target contours a match covers.
fn covered(m: &Match) -> Vec<usize> {
    let mut out: Vec<usize> = m.runs.iter().map(|r| r.contour).collect();
    out.sort_unstable();
    out
}

// ── Fused attachments ───────────────────────────────────────────────────────────────────────────

/// Fused groups (a base and an attachment drawn as one outline) one layer is searched for.
const MAX_FUSED_GROUPS: usize = 4;
/// Bases tried for one fused group.
const MAX_FUSED_BASES: usize = 4;
/// Attachments checked against one placed base.
const MAX_FUSED_TRIES: usize = 8;
/// How many bases that are not worked out yet [`fused`] asks about before it is done over.
const MAX_ASKED_AT_ONCE: usize = 32;
/// Most bases one edge may name and still propose attachments: an edge that many glyphs share
/// costs more to follow than it tells.
const MAX_EDGE_BUCKET: usize = 4_096;
/// Most nodes after the first that one edge covers (an on-curve node to the next).
const MAX_EDGE_NODES: usize = 8;

/// Every base contour's edges, by [`edges`] key: the base and where its edge starts.
type EdgeIndex = HashMap<u64, Vec<(usize, Point)>>;

/// The edges of a closed contour, from each on-curve node to the next: a key made of the
/// following nodes' kinds and their offsets from the first, rounded to whole units, with the
/// first node's index. The same edge has the same key wherever it is drawn; the first node's own
/// kind is left out, since the segment that ends there can change where another outline joins.
fn edges(c: &Contour) -> Vec<(u64, usize)> {
    let n = c.nodes.len();
    let mut out = Vec::new();
    if !c.closed {
        return out;
    }
    for (i, a) in c.nodes.iter().enumerate() {
        if !a.on_curve() {
            continue;
        }
        let mut h = DefaultHasher::new();
        for k in 1..=MAX_EDGE_NODES {
            let Some(b) = i.checked_add(k).and_then(|j| j.checked_rem(n)).and_then(|j| c.nodes.get(j)) else { break };
            let d = b.point - a.point;
            // Coordinates are within the model's limits, so the casts are exact.
            (b.kind, d.x.round() as i64, d.y.round() as i64).hash(&mut h);
            if b.on_curve() {
                out.push((h.finish(), i));
                break;
            }
        }
    }
    out
}

fn edge_index(list: &[Base]) -> (EdgeIndex, usize) {
    let mut index: EdgeIndex = HashMap::new();
    let mut cost = 0usize;
    for (b, base) in list.iter().enumerate() {
        cost = cost.saturating_add(base.nodes);
        for c in &base.contours {
            for (key, i) in edges(c) {
                if let Some(node) = c.nodes.get(i) {
                    index.entry(key).or_default().push((b, node.point));
                }
            }
        }
    }
    (index, cost)
}

/// The box around the nodes of `contours` moved by `at`.
fn node_box(contours: &[Contour], at: Vec2) -> Option<(Point, Point)> {
    let mut points = contours.iter().flat_map(|c| &c.nodes).map(|n| n.point + at);
    let first = points.next()?;
    Some(points.fold((first, first), |(lo, hi), p| (Point::new(lo.x.min(p.x), lo.y.min(p.y)), Point::new(hi.x.max(p.x), hi.y.max(p.y)))))
}

fn inside_box(inner: (Point, Point), outer: (Point, Point), slack: f64) -> bool {
    inner.0.x >= outer.0.x - slack && inner.0.y >= outer.0.y - slack && inner.1.x <= outer.1.x + slack && inner.1.y <= outer.1.y + slack
}

fn boxes_meet(a: (Point, Point), b: (Point, Point), slack: f64) -> bool {
    a.0.x <= b.1.x + slack && b.0.x <= a.1.x + slack && a.0.y <= b.1.y + slack && b.0.y <= a.1.y + slack
}

/// `v` rounded to `grid` (unchanged when the grid is off).
fn snap(v: Vec2, grid: f64) -> Vec2 {
    if grid > 0.0 && grid.is_finite() { Vec2::new((v.x / grid).round() * grid, (v.y / grid).round() * grid) } else { v }
}

/// The bases a fused glyph named `name` may be built on: those the glyph database's recipe
/// names, and letters whose name starts the glyph's name (`L` in `Lslash`, `Ge-cy` in
/// `Gestroke-cy`); ranked before the glyph, not combining marks, not composites of several
/// glyphs. The recipe's first, then the longer name, then more nodes.
fn fused_bases(bases: &Bases, name: &str, own: Rank, recipe: &Recipe) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    let mut add = |b: usize| {
        if !found.contains(&b) {
            found.push(b);
        }
    };
    for n in &recipe.names {
        if let Some(&b) = bases.by_name.get(n.as_str()) {
            add(b);
        }
    }
    for u in &recipe.code_points {
        for &b in bases.by_unicode.get(u).map_or(&[][..], Vec::as_slice) {
            add(b);
        }
    }
    let st = stem(name);
    let (letters, script) = st.split_once('-').map_or((st, None), |(l, s)| (l, Some(s)));
    for len in (1..letters.len()).rev() {
        let Some(prefix) = letters.get(..len) else { continue };
        if let Some(&b) = bases.by_name.get(prefix) {
            add(b);
        }
        if let Some(script) = script
            && let Some(&b) = bases.by_name.get(format!("{prefix}-{script}").as_str())
        {
            add(b);
        }
    }
    let mut out: Vec<(bool, Reverse<usize>, Reverse<usize>, usize)> = found
        .into_iter()
        .filter_map(|b| {
            let base = bases.list.get(b)?;
            let fits = base.rank < own && base.name != name && !base.comb && !bases.composite_for(b, own.0);
            fits.then(|| (!recipe.holds(base), Reverse(stem(base.name).len()), Reverse(base.nodes), b))
        })
        .collect();
    out.sort();
    out.into_iter().take(MAX_FUSED_BASES).map(|(.., b)| b).collect()
}

/// A base and an attachment found fused, and the contours of the search they draw.
struct Fused {
    covered: Vec<usize>,
    base: Component,
    attachment: Component,
}

/// Looks in `alive` (the contours of glyph `name` no whole base matched) for a base and an
/// attachment that overlap removal fused into one outline: the base ([`fused_bases`]) is placed
/// where most of its on-curve nodes kept their places (at least half); target edges with an end
/// the base does not explain propose attachments, any base ranked before the glyph, by the
/// [`edges`] they share; the ones that most edges agree on are checked first, then by
/// [`preference`] (an attachment whose anchor meets the base's comes first). The first that,
/// filled with the base, draws the target contours they reach within the tolerance
/// ([`fused_fits`]) is used. Translations only; offsets are rounded to the grid when the check
/// still holds.
#[allow(clippy::too_many_arguments)]
fn fused(
    name: &str,
    own: Rank,
    alive: &[Contour],
    bases: &Bases,
    recipe: &Recipe,
    placed: &[(Vec<usize>, Component)],
    opts: &MatchOptions,
    grid: f64,
    work: &mut usize,
) -> Option<Fused> {
    let tol = opts.tolerance;
    let slack = tol + JOIN_SLACK;
    let whole = node_box(alive, Vec2::ZERO)?;
    let boxes: Vec<Option<(Point, Point)>> = alive.iter().map(|c| node_box(std::slice::from_ref(c), Vec2::ZERO)).collect();
    let suffixes: HashSet<&str> = name.split('.').skip(1).collect();
    let first = fused_bases(bases, name, own, recipe);
    if bases.waits() {
        return None;
    }
    for b in first {
        let Some(base) = bases.list.get(b) else { continue };
        let total = base.contours.iter().flat_map(|c| &c.nodes).filter(|n| n.on_curve()).count();
        let Some((at, count)) = partial_offset(&base.contours, alive, tol, work) else { continue };
        if count.saturating_mul(2) < total {
            continue;
        }
        let rounded = snap(at, grid);
        let at = if rounded != at && coinciding(&base.contours, rounded, alive, tol, work) >= count { rounded } else { at };
        if !node_box(&base.contours, at).is_some_and(|bx| inside_box(bx, whole, slack)) {
            continue;
        }
        // Target edges with an end that no node of the placed base explains.
        let base_points: Vec<Point> = base.contours.iter().flat_map(|c| &c.nodes).filter(|n| n.on_curve()).map(|n| n.point + at).collect();
        let cost: usize = alive.iter().map(|c| c.nodes.len()).sum::<usize>().saturating_mul(base_points.len()).saturating_mul(2);
        if !spend(work, cost) {
            return None;
        }
        let explained = |p: Point| base_points.iter().any(|q| (*q - p).hypot() <= tol + EPSILON);
        let index = bases.edges.get_or_init(|| {
            let (index, cost) = edge_index(&bases.list);
            spend(work, cost);
            index
        });
        let cell = (2.0 * tol).max(1.0);
        let mut votes: HashMap<(usize, i64, i64), (usize, Vec2)> = HashMap::new();
        // Each contour both ways round: a part drawn the other way has its edges reversed.
        let both_ways = alive.iter().flat_map(|c| [Some(c.clone()), c.reversed().ok()]).flatten();
        for contour in both_ways {
            let ons: Vec<usize> = contour.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()).map(|(i, _)| i).collect();
            for (key, i) in edges(&contour) {
                let Some(a) = contour.nodes.get(i) else { continue };
                let next = ons.iter().find(|&&j| j > i).or(ons.first()).and_then(|&j| contour.nodes.get(j));
                if explained(a.point) && next.is_none_or(|n| explained(n.point)) {
                    continue;
                }
                let Some(list) = index.get(&key) else { continue };
                if list.len() > MAX_EDGE_BUCKET || !spend(work, list.len()) {
                    continue;
                }
                for &(m, start) in list {
                    let d = a.point - start;
                    // Coordinates are within the model's limits, so the casts are exact.
                    let slot = votes.entry((m, (d.x / cell).round() as i64, (d.y / cell).round() as i64)).or_insert((0, Vec2::ZERO));
                    slot.0 += 1;
                    slot.1 += d;
                }
            }
        }
        let with_base: Vec<(Vec<usize>, Component)> =
            placed.iter().cloned().chain([(Vec::new(), component(base.name, Affine::translate(at)))]).collect();
        let mut tries: Vec<(Reverse<usize>, Pref, usize, Vec2)> = votes
            .into_iter()
            .filter_map(|((m, ..), (n, sum))| {
                let mark = bases.list.get(m)?;
                let s = sum / n as f64;
                let usable = mark.rank < own && mark.name != name;
                let placed_ok = usable && node_box(&mark.contours, s).is_some_and(|bx| inside_box(bx, whole, slack));
                placed_ok
                    .then(|| (Reverse(n), preference(mark, false, anchor_fit(bases, mark, s, &with_base, tol), name, &suffixes, recipe, s), m, s))
            })
            .collect();
        tries.sort_by(|x, y| x.0.cmp(&y.0).then(pref_cmp(&x.1, &y.1)));
        // Working out whether a base is a composite is dear, so only those that would be checked are asked about.
        let mut usable = tries.into_iter().map(|(_, _, m, s)| (m, s)).filter(|(m, _)| !bases.composite_for(*m, own.0));
        let tries: Vec<(usize, Vec2)> = usable.by_ref().take(MAX_FUSED_TRIES).collect();
        if bases.waits() {
            // More of them at once: each of these rounds searches the glyph again from the start.
            usable.take_while(|_| bases.asked.borrow().len() < MAX_ASKED_AT_ONCE).for_each(drop);
            return None;
        }
        for (m, s) in tries {
            let Some(mark) = bases.list.get(m) else { continue };
            if *work == 0 {
                return None;
            }
            let reach = node_box(&base.contours, at)
                .zip(node_box(&mark.contours, s))
                .map(|(x, y)| (Point::new(x.0.x.min(y.0.x), x.0.y.min(y.0.y)), Point::new(x.1.x.max(y.1.x), x.1.y.max(y.1.y))));
            let Some(reach) = reach else { continue };
            let covered: Vec<usize> =
                (0..alive.len()).filter(|&c| boxes.get(c).copied().flatten().is_some_and(|bx| boxes_meet(bx, reach, slack))).collect();
            let target: Vec<Contour> = covered.iter().filter_map(|&c| alive.get(c).cloned()).collect();
            let rounded = snap(s, grid);
            let fits = |s: Vec2, work: &mut usize| fused_fits(&base.contours, at, &mark.contours, s, &target, tol, work);
            let s = if rounded != s && fits(rounded, work) {
                rounded
            } else if fits(s, work) {
                s
            } else {
                continue;
            };
            return Some(Fused {
                covered,
                base: component(base.name, Affine::translate(at)),
                attachment: component(mark.name, Affine::translate(s)),
            });
        }
    }
    None
}

/// Finds base outlines in the paths of `t` (from `layer` of glyph `name`): bases from the
/// largest down; a base that is itself a composite of several glyphs is left out where it
/// would cover only part of the glyph ([`Bases::composite_for`]); of the bases with the same
/// outline that match the same paths, the one [`preference`] puts first is used. What it gives counts
/// only while no base was asked for that is not worked out ([`Bases::asked`]).
fn finish(layer: &Layer, name: &str, t: &Target, bases: &Bases, opts: &MatchOptions, grid: f64, work: &mut usize) -> Option<Detected> {
    let Target { slots, contours, nodes, rank, candidates } = t;
    let mut list: Vec<&Base> = candidates.iter().filter(|&&b| !bases.composite_for(b, *nodes)).filter_map(|&b| bases.list.get(b)).collect();
    let mut recipe_of: Option<Recipe> = None;
    list.sort_by_cached_key(|b| (Reverse(b.nodes), Reverse(named_len(b.name, name)), !b.comb, b.rank));
    let mut tried = vec![false; list.len()];

    // The contours not claimed yet, and their positions in `contours`.
    let mut sigs = sorted_sigs(contours);
    let mut alive: Vec<Contour> = contours.clone();
    let mut alive_at: Vec<usize> = (0..contours.len()).collect();
    let mut entries: Vec<(Vec<usize>, Component)> = Vec::new();
    // Where each outline ([`Base::outline`]) lies in `alive`: many glyphs may be drawn alike.
    let mut matches: HashMap<usize, Rc<Vec<Match>>> = HashMap::new();
    for k in 0..list.len() {
        if *work == 0 || alive.is_empty() {
            break;
        }
        let (Some(&base), Some(false)) = (list.get(k), tried.get(k).copied()) else { continue };
        if !spend(work, sigs.len()) || !sub_multiset(&base.sigs, &sigs) {
            continue;
        }
        let mut find = |b: &Base, work: &mut usize| {
            Rc::clone(matches.entry(b.outline).or_insert_with(|| Rc::new(match_outline_within(&b.contours, &alive, opts, work))))
        };
        let found = find(base, work);
        let Some(first) = found.first() else { continue };
        let paths = covered(first);
        let mut twins: Vec<(&Base, Rc<Vec<Match>>)> = vec![(base, Rc::clone(&found))];
        for j in k.saturating_add(1)..list.len() {
            let (Some(&twin), Some(false)) = (list.get(j), tried.get(j).copied()) else { continue };
            if twin.sigs != base.sigs {
                continue;
            }
            if !spend(work, 1) {
                break;
            }
            let theirs = find(twin, work);
            if !theirs.first().is_some_and(|m| covered(m) == paths) {
                continue;
            }
            if let Some(slot) = tried.get_mut(j) {
                *slot = true;
            }
            twins.push((twin, theirs));
        }
        let mut best = 0;
        // Each twin's suffixes are looked up among the glyph's below.
        let compares = twins.iter().fold(0usize, |n, (b, _)| n.saturating_add(b.suffixes.len()));
        if twins.len() > 1 && spend(work, compares) {
            let r = recipe_of.get_or_insert_with(|| recipe(bases.font, bases.data, name));
            let suffixes: HashSet<&str> = name.split('.').skip(1).collect();
            let group: Vec<&Base> = twins.iter().map(|(b, _)| *b).collect();
            let latin = bases.latin_copies(&group);
            let prefs: Vec<Option<Pref>> = twins
                .iter()
                .zip(latin)
                .map(|((b, f), l)| {
                    f.first().map(|m| preference(b, l, anchor_fit(bases, b, shift(m), &entries, opts.tolerance), name, &suffixes, r, shift(m)))
                })
                .collect();
            for (i, p) in prefs.iter().enumerate() {
                if let (Some(p), Some(Some(q))) = (p, prefs.get(best))
                    && better(p, q)
                {
                    best = i;
                }
            }
        }
        let Some((base, found)) = twins.into_iter().nth(best) else { continue };
        let mut claimed: HashSet<usize> = HashSet::new();
        for m in found.iter() {
            let affine = rounded(m, &base.contours, &alive, grid, opts.tolerance, work);
            let shapes: Vec<usize> = m.runs.iter().filter_map(|r| alive_at.get(r.contour).and_then(|&c| slots.get(c)).copied()).collect();
            claimed.extend(m.runs.iter().map(|r| r.contour));
            entries.push((shapes, component(base.name, affine)));
        }
        spend(work, alive.len());
        let (mut keep, mut keep_at) = (Vec::new(), Vec::new());
        for (i, (c, at)) in alive.into_iter().zip(alive_at).enumerate() {
            if !claimed.contains(&i) {
                keep.push(c);
                keep_at.push(at);
            }
        }
        (alive, alive_at) = (keep, keep_at);
        matches.clear();
        sigs = sorted_sigs(&alive);
    }
    // Attachments that overlap removal fused into a base's outline.
    for _ in 0..MAX_FUSED_GROUPS {
        if *work == 0 || alive.is_empty() {
            break;
        }
        let r = recipe_of.get_or_insert_with(|| recipe(bases.font, bases.data, name));
        let Some(group) = fused(name, *rank, &alive, bases, r, &entries, opts, grid, work) else { break };
        let shapes: Vec<usize> = group.covered.iter().filter_map(|&c| alive_at.get(c).and_then(|&at| slots.get(at)).copied()).collect();
        entries.push((shapes.clone(), group.base));
        entries.push((shapes, group.attachment));
        let (mut keep, mut keep_at) = (Vec::new(), Vec::new());
        for (i, (c, at)) in alive.into_iter().zip(alive_at).enumerate() {
            if !group.covered.contains(&i) {
                keep.push(c);
                keep_at.push(at);
            }
        }
        (alive, alive_at) = (keep, keep_at);
    }
    if entries.is_empty() {
        return None;
    }
    let (layer, created) = replace_paths(layer, &entries);
    let components = entries.into_iter().map(|(_, c)| c.glyph).collect();
    Some(Detected { layer, components, created })
}

/// What detection makes of `layer` of glyph `name` (at `order`). A base glyph's layer is worked
/// out once per run and kept, since other glyphs may need to know whether it is a composite.
fn detect_layer(layer: &Layer, name: &str, order: usize, bases: &mut Bases, opts: &MatchOptions, grid: f64, work: &mut usize) -> Option<Detected> {
    if let Some(&b) = bases.by_name.get(name)
        && bases.list.get(b).is_some_and(|base| std::ptr::eq(base.layer, layer))
    {
        work_out(bases, vec![b], opts, grid, work);
        return bases.found.get(b).cloned().flatten();
    }
    let t = target(layer, name, order, bases, work)?;
    let mut unknown = unknown_parts(&t, bases);
    loop {
        work_out(bases, unknown, opts, grid, work);
        if *work == 0 {
            return None;
        }
        let found = finish(layer, name, &t, bases, opts, grid, work);
        unknown = bases.asked.take().into_iter().collect();
        if unknown.is_empty() || *work == 0 {
            return found;
        }
    }
}

fn detect_composites(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("font.detectComposites", value)?;
    let opts = match_options(&p)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let glyphs = match p.opt_glyphs("glyphs", font)? {
        Some(list) => list,
        None => font.glyphs.iter().map(|g| g.name.clone()).collect(),
    };
    let ids = layer_ids(&p, font)?;
    let grid = grid(font);
    let mut out = Outcome::default();
    let mut warnings: Vec<String> = Vec::new();
    let mut changes: Vec<(String, Layer)> = Vec::new();
    let mut count = 0usize;
    let mut stopped: Option<String> = None;
    let mut work = MAX_DETECT_WORK;
    let mut bases: HashMap<String, Bases<'_>> = HashMap::new();
    let mut anchors = AnchorCache::new(&data);
    for name in &glyphs {
        crate::work::check()?;
        if work == 0 {
            stopped = Some(format!("the work limit was reached before glyph `{name}`; the glyphs from there on were not searched"));
            break;
        }
        let (Some(order), Some(glyph)) = (font.glyphs.position(name), font.glyph(name)) else { continue };
        if glyph.info.locked {
            out.skip(name, None, "the glyph is locked");
            continue;
        }
        let mut per_layer: Vec<Vec<String>> = Vec::new();
        let mut changed = false;
        for id in &ids {
            let Some(layer) = glyph.layers.iter().find(|l| l.id == *id) else { continue };
            let base_list = bases.entry(id.clone()).or_insert_with(|| Bases::new(font, &data, id));
            match detect_layer(layer, name, order, base_list, &opts, grid, &mut work) {
                Some(mut d) => {
                    settle_alignment(font, glyph, &mut d.layer, &d.created, opts.tolerance, &mut anchors);
                    count += d.components.len();
                    per_layer.push(d.components);
                    changes.push((name.clone(), d.layer));
                    changed = true;
                }
                None => per_layer.push(Vec::new()),
            }
        }
        if changed {
            out.glyphs.push(name.clone());
            if per_layer.windows(2).any(|w| w.first() != w.get(1)) {
                warnings.push(format!("glyph `{name}`: its layers got different components, so its masters may no longer match"));
            }
        }
    }
    if work == 0 && stopped.is_none() {
        stopped = Some("the work limit was reached; the last glyphs searched may hold more matches".to_string());
    }
    if !changes.is_empty() {
        s.edit("Detect Composites", |font| {
            for (name, layer) in changes {
                let mut g = font.glyph_mut(&name)?;
                if let Some(slot) = g.layers.iter_mut().find(|l| l.id == layer.id) {
                    *slot = layer;
                }
            }
            Ok(())
        })?;
    }
    Ok(json!({"glyphs": out.glyphs, "components": count, "skipped": out.skipped, "warnings": warnings, "stopped": stopped}))
}

// ── Detect Component ────────────────────────────────────────────────────────────────────────────

fn detect_component(s: &mut Session, value: &Value) -> Result<Value> {
    const ID: &str = "path.detectComponent";
    let p = Params::new(ID, value)?;
    let opts = MatchOptions { max_matches: 1, ..match_options(&p)? };
    let chosen = match (indices(&p, "shapes")?, indices(&p, "paths")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `shapes` or `paths`, not both")),
        (a, b) => a.or(b),
    };
    let mut t = Targets::new(ID, p.str("glyph")?, p.opt_str("layer")?.map(str::to_string));
    let (new_layer, base_name, affine) = {
        let font = s.font()?;
        let r = t.resolve(font)?;
        crate::check_unlocked(r.glyph)?;
        let layer = r.layer;
        let which: Vec<usize> = match chosen {
            Some(list) => list,
            None => layer.shapes.iter().enumerate().filter(|(_, sh)| matches!(sh, Shape::Path(_))).map(|(i, _)| i).collect(),
        };
        if which.is_empty() {
            return Err(p.bad("the layer has no paths"));
        }
        let mut contours = Vec::with_capacity(which.len());
        let dressed = dressed(layer);
        for &i in &which {
            match layer.shapes.get(i) {
                Some(Shape::Path(_)) if dressed.contains(&i) => {
                    return Err(p.bad(format!("path {i} holds corner components or other attachments: decompose or remove them first")));
                }
                Some(Shape::Path(path)) if path.info.locked => return Err(p.bad(format!("path {i} is locked"))),
                Some(Shape::Path(path)) if path.closed && !path.nodes.is_empty() => contours.push(contour(path)),
                Some(Shape::Path(_)) => return Err(p.bad(format!("path {i} is open or empty; only closed paths make a component"))),
                Some(_) => return Err(p.bad(format!("shape {i} is not a path"))),
                None => {
                    return Err(p.bad(format!(
                        "shape {i} does not resolve: the layer has {} {shapes}",
                        layer.shapes.len(),
                        shapes = glyphcraft_model::noun(layer.shapes.len(), "shape", "shapes")
                    )));
                }
            }
        }
        let sigs = sorted_sigs(&contours);
        let grid = grid(font);
        let mut work = MAX_DETECT_WORK;
        let mut found: Option<(String, Affine)> = None;
        for g in font.glyphs.iter() {
            if g.name == t.glyph || work == 0 {
                continue;
            }
            let Some(base_layer) = g.layers.iter().find(|l| l.id == layer.id) else { continue };
            let Some((base, _)) = base_outline(base_layer) else { continue };
            if sorted_sigs(&base) != sigs {
                continue;
            }
            if let Some(m) = match_outline_within(&base, &contours, &opts, &mut work).first() {
                found = Some((g.name.clone(), rounded(m, &base, &contours, grid, opts.tolerance, &mut work)));
                break;
            }
        }
        let Some((base_name, affine)) = found else {
            let why = if work == 0 { "the search reached its work limit before finding" } else { "there is" };
            return Err(p.bad(format!("{why} no glyph whose whole outline equals the chosen paths")));
        };
<<<<<<< HEAD
        let (mut new_layer, placed) = replace_paths(layer, &[(which, component(&base_name, affine))]);
        settle_alignment(font, r.glyph, &mut new_layer, &placed, opts.tolerance, &mut AnchorCache::new());
||||||| merged common ancestors
        let (mut new_layer, placed, done) = replace_paths(layer, &t.glyph, &[(which, component(&base_name, affine))]);
        settle_alignment(font, r.glyph, &mut new_layer, &placed, opts.tolerance, &mut AnchorCache::new());
=======
        let (mut new_layer, placed, done) = replace_paths(layer, &t.glyph, &[(which, component(&base_name, affine))]);
        settle_alignment(font, r.glyph, &mut new_layer, &placed, opts.tolerance, &mut AnchorCache::new(&*s.glyph_data()?));
>>>>>>> e40686b
        t.layer = Some(layer.id.clone());
        t.shapes = placed;
        (new_layer, base_name, affine)
    };
    s.edit("Detect Component", |font| {
        t.edit_layer(font, |l| {
            *l = new_layer;
            Ok(())
        })
    })?;
    Ok(json!({"glyph": t.glyph, "layer": t.layer, "component": base_name, "transform": affine.as_coeffs(), "selection": t.to_json()}))
}
