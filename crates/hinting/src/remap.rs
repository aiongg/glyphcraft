//! What names nodes and shapes by number kept on them after an edit, in the same undo step.
//!
//! A stored hint, a corner component, a cap and the link of a guide name a node by the numbers of the file. After an edit each such
//! reference is rewritten: the number it had, the node that had this number before, the number that node has now. Which node is
//! which says [`Kept`], by the ids of the document ([`follow_layers`], [`follow_masters`]) or, halfway through an edit and in fonts
//! that are no document, by the rules that give those ids ([`remap_layer`], [`remap_after_edit`]).
//!
//! A hint is compared with itself before the edit, whichever side of the layer it is on now, and each of its references for itself.
//! One that says what it said follows its node; one the edit wrote stands. So a hint whose other end was dragged to a new node in the
//! edit that inserted a node before the first one keeps both. A hint the edit added stands as a whole.
//!
//! What becomes of a reference whose node is gone, or is on the other side of the layer now:
//!
//! | It is in | Then |
//! |---|---|
//! | a PostScript hint | the end becomes a number, the node's last y (horizontal hints) or x (vertical hints) |
//! | a TrueType instruction | the instruction is removed and reported; the others of a triple become plain Stem instructions |
//! | a corner, cap or segment component, a brush | it is removed and reported |
//! | a guide or a metric line | the link is dropped and reported (`remap_guides`) |
//!
//! Where an edit removes overlaps ([`Renumbered::overlap`], [`RemapMode::OverlapRemoval`]), a TrueType instruction and a corner on a
//! node that is gone move to the nearest on-curve node the edit made, and so do those on an intersection of two segments that did not
//! both stay what they were (the handbook's rule for Remove Overlaps at export, `hinting.tt.export.overlapRemovalMovesHints`).
//!
//! The `origin` of a corner, cap or segment component and of a brush counts the layer's shapes, components included, and a closed
//! path's nodes in file order, so it is stored anew also when a shape before the path comes or goes. A cap names its first node, a
//! segment component and a brush the node that ends their segment, so a node inserted before or inside the segment leaves them on
//! it. One that sits on a component follows that.
//!
//! Left alone: layers in which nothing that a number could name came, went or changed places; the sides and layers the command lists
//! in [`Renumbered`]; references that named nothing before the edit; hints that can't be read or are of a kind nobody knows. A layer
//! that needs no change keeps its value, and a font that needs none its glyphs.
//!
//! The engine runs [`follow_layers`] and [`follow_masters`] in `Session::edit`, so the next edit of the same command finds the
//! references right. Rows: `hinting.ps.manual.linkOnDrop` (links survive edits), `hinting.ps.masters.transferByNodeLink`,
//! `hinting.tt.export.overlapRemovalMovesHints` (the editor half).

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::attach;
use glyphcraft_model::corner::{CornerTarget, corner_hint};
use glyphcraft_model::plist::Value;
use glyphcraft_model::{Font, Glyph, Hint, Kept, Layer, LayerSide, Node, Path, Renamed, Shape, hints_before};

use crate::noderef::{Syntax, put};
use crate::{Edge, HintingError, MAX_LAYER_HINTS, NodeOrder, NodeRef, PsHint, TtInstruction, TtKind, TtPoint};

/// Two chords closer to parallel than this have no intersection.
const PARALLEL: f64 = 1e-6;

/// The sides of a layer, in the order in which [`glyphcraft_model::Before`] has them.
pub(crate) const SIDES: [LayerSide; 2] = [LayerSide::Foreground, LayerSide::Background];

/// What following the nodes did to a layer or a font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemapReport {
    /// Messages for removed TrueType instructions, corners and other attachments and links, one each: glyph, layer, what.
    pub removed: Vec<String>,
    /// PostScript edges turned into numbers.
    pub unlinked: usize,
    /// TrueType points and corner components moved to a node the overlap removal created.
    pub moved: usize,
}

impl RemapReport {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.unlinked == 0 && self.moved == 0
    }

    pub fn add(&mut self, other: RemapReport) {
        self.removed.extend(other.removed);
        self.unlinked += other.unlinked;
        self.moved += other.moved;
    }
}

/// The reports of all edits of a command, by layer, so that those of a layer the command puts back as it was can go again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Upkeep {
    /// Of the guides and metric lines of the masters.
    masters: RemapReport,
    /// By glyph and layer id, in the order in which they came.
    layers: Vec<((String, String), RemapReport)>,
}

impl Upkeep {
    pub fn add(&mut self, glyph: &str, layer: &str, report: RemapReport) {
        if !report.is_empty() {
            self.layers.push(((glyph.to_string(), layer.to_string()), report));
        }
    }

    pub fn add_for_masters(&mut self, report: RemapReport) {
        self.masters.add(report);
    }

    pub fn extend(&mut self, other: Upkeep) {
        self.masters.add(other.masters);
        self.layers.extend(other.layers);
    }

    /// Drops what was reported of a layer.
    pub fn forget(&mut self, glyph: &str, layer: &str) {
        self.layers.retain(|((of, id), _)| of != glyph || id != layer);
    }

    /// Everything together.
    pub fn total(self) -> RemapReport {
        let mut all = self.masters;
        self.layers.into_iter().for_each(|(_, report)| all.add(report));
        all
    }
}

/// What a command says of its own edit: which hints it renumbered itself, which layers it put back, and the glyphs it renamed.
#[derive(Clone, Debug, Default)]
pub struct Renumbered {
    /// The layer sides whose hints stand as the edit left them: (glyph, layer id, background).
    sides: HashSet<(String, String, bool)>,
    /// The layers put back as an earlier state of the document or a file has them, (glyph, layer id): what their hints and guides
    /// name is right as it is. With an empty layer id, the glyph's own data. With an empty glyph, the global guides of the master
    /// of that id; with both empty, the metric lines of all masters.
    pub states: HashSet<(String, String)>,
    /// Whether the edit removes overlaps, so that what was on a node it took away moves to the nearest one it made.
    pub overlap: bool,
    /// By name after the edit, the name a renamed glyph had before it; `None` for a glyph made under a
    /// name that a renamed one gave up.
    before: HashMap<String, Option<String>>,
    /// What renumbering removed or unlinked, reported with the upkeep's own.
    pub report: RemapReport,
}

impl Renumbered {
    pub fn insert(&mut self, glyph: &str, layer: &str, side: LayerSide) {
        self.sides.insert((glyph.to_string(), layer.to_string(), side == LayerSide::Background));
    }

    /// Takes both sides of a layer off the list, for one that is as it was before the edit again. The report goes with the last
    /// one.
    pub fn forget(&mut self, glyph: &str, layer: &str) {
        for background in [false, true] {
            self.sides.remove(&(glyph.to_string(), layer.to_string(), background));
        }
        if self.sides.is_empty() {
            self.report = RemapReport::default();
        }
    }

    pub fn contains(&self, glyph: &str, layer: &str, side: LayerSide) -> bool {
        // Most commands list nothing: skip building the key.
        !self.sides.is_empty() && self.sides.contains(&(glyph.to_string(), layer.to_string(), side == LayerSide::Background))
    }

    pub fn is_empty(&self) -> bool {
        self.sides.is_empty() && self.report.is_empty()
    }

    /// Lists the sides of the glyphs in `renames`, all renamed at once, under their new names.
    pub fn rename_sides(&mut self, renames: &[Renamed]) {
        if self.sides.is_empty() || renames.is_empty() {
            return;
        }
        let to: HashMap<&str, &str> = renames.iter().map(|r| (r.from.as_str(), r.to.as_str())).collect();
        self.sides = std::mem::take(&mut self.sides)
            .into_iter()
            .map(|(glyph, layer, back)| match to.get(glyph.as_str()) {
                Some(new) => ((*new).to_string(), layer, back),
                None => (glyph, layer, back),
            })
            .collect();
    }

    /// Sets the glyphs the whole edit renamed, from their names before it to their names after it.
    pub fn set_renames(&mut self, renames: &[Renamed]) {
        self.before = renames.iter().map(|r| (r.to.clone(), Some(r.from.clone()))).collect();
        for r in renames {
            self.before.entry(r.from.clone()).or_insert(None);
        }
    }

    /// The renamed glyphs' names after the edit, by their names before it.
    pub(crate) fn names_after(&self) -> HashMap<&str, &str> {
        self.before.iter().filter_map(|(now, was)| Some((was.as_deref()?, now.as_str()))).collect()
    }

    /// The glyph of `old`, the font before the edit, that the glyph named `name` after it was.
    pub(crate) fn glyph_before<'a>(&self, old: &'a Font, name: &str) -> Option<&'a Arc<Glyph>> {
        match self.before.get(name) {
            Some(was) => old.glyph(was.as_deref()?),
            None => old.glyph(name),
        }
    }

    /// Lists a layer, or one of the others of [`Renumbered::states`], that the edit put back as an earlier state of the document or
    /// a file has it.
    pub fn put_back(&mut self, glyph: &str, layer: &str) {
        self.states.insert((glyph.to_string(), layer.to_string()));
    }

    pub fn is_put_back(&self, glyph: &str, layer: &str) -> bool {
        !self.states.is_empty() && self.states.contains(&(glyph.to_string(), layer.to_string()))
    }

    /// Adds what `other` lists and reports to this.
    pub fn extend(&mut self, other: Renumbered) {
        self.sides.extend(other.sides);
        self.states.extend(other.states);
        self.overlap |= other.overlap;
        self.report.add(other.report);
    }
}

/// How references to nodes the edit removed are treated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RemapMode {
    /// A removed node is gone (see the module doc).
    #[default]
    Edit,
    /// What was on a node that is gone moves to the nearest on-curve node the edit made.
    OverlapRemoval,
}

/// The glyph of `old` that `new`, at index `i` of the edited font, was before the edit that renamed
/// what `done` says; `None` for a glyph the edit added or left as it was. One that both fonts share costs one comparison.
pub fn changed_from<'a>(old: &'a Font, i: usize, new: &Arc<Glyph>, done: &Renumbered) -> Option<&'a Arc<Glyph>> {
    // Most edits rename nothing and leave the glyph where it was: skip the lookup by name, and do not
    // even look into the glyphs both fonts share.
    let prev = match old.glyphs.as_arcs().get(i) {
        Some(b) if done.before.is_empty() && Arc::ptr_eq(b, new) => return None,
        Some(b) if b.name == new.name && done.before.is_empty() => b,
        _ => done.glyph_before(old, &new.name)?,
    };
    (!Arc::ptr_eq(prev, new)).then_some(prev)
}

/// How the ways of telling the shapes and nodes of a layer apart compare it before and after an edit.
pub(crate) type Compare = for<'a> fn(&'a Layer, &'a Layer) -> Kept<'a>;

fn by_number<'a>(was: &'a Layer, now: &'a Layer) -> Kept<'a> {
    Kept::numbered(was, now)
}

fn by_rules<'a>(was: &'a Layer, now: &'a Layer) -> Kept<'a> {
    Kept::worked_out(was, now)
}

/// Keeps the hints and the links of the local guides of `new`, which an edit made of `old`, on the nodes they were on. Both are
/// states of one document, `new` numbered already. `done` is what the command says of its edit. What was removed goes into `upkeep`.
pub fn follow_layers(old: &Font, new: &mut Font, done: &Renumbered, upkeep: &mut Upkeep) {
    layers(old, new, done, by_number, upkeep);
}

/// [`follow_layers`] for the global guides of the masters and the links of their metric lines, whose metrics they follow as well.
pub fn follow_masters(old: &Font, new: &mut Font, done: &Renumbered, upkeep: &mut Upkeep) {
    masters(old, new, done, by_number, upkeep);
}

/// `new`, which was `old`, with everything [`follow_layers`] and [`follow_masters`] keep on its nodes, for fonts that are no
/// document: which node is which is worked out. `new` comes back with the same glyphs when nothing needs to change.
pub fn remap_after_edit(old: &Font, mut new: Font, mode: RemapMode, done: &Renumbered) -> Result<(Font, RemapReport), HintingError> {
    let mut upkeep = Upkeep::default();
    let overlap = done.overlap || mode == RemapMode::OverlapRemoval;
    let done = if overlap == done.overlap { Cow::Borrowed(done) } else { Cow::Owned(Renumbered { overlap, ..done.clone() }) };
    masters(old, &mut new, &done, by_rules, &mut upkeep);
    layers(old, &mut new, &done, by_rules, &mut upkeep);
    Ok((new, upkeep.total()))
}

fn masters(old: &Font, new: &mut Font, done: &Renumbered, compare: Compare, upkeep: &mut Upkeep) {
    // Before the glyphs are compared: removing or reordering metrics changes no glyph.
    crate::remap_guides::renumber_line_links(old, new, done);
    if !std::ptr::eq(old.glyphs.as_arcs(), new.glyphs.as_arcs()) {
        let mut report = RemapReport::default();
        crate::remap_guides::follow_in_masters(old, new, done, compare, &mut report);
        upkeep.add_for_masters(report);
    }
}

fn layers(old: &Font, new: &mut Font, done: &Renumbered, compare: Compare, upkeep: &mut Upkeep) {
    let now = new.glyphs.as_arcs();
    if std::ptr::eq(now, old.glyphs.as_arcs()) {
        return;
    }
    let mut edits: Vec<(usize, Vec<(usize, Layer)>)> = Vec::new();
    for (i, glyph) in now.iter().enumerate() {
        let Some(prev) = changed_from(old, i, glyph, done) else { continue };
        let mut found = Vec::new();
        for (nth, layer) in glyph.layers.iter().enumerate() {
            let name = &glyph.name;
            let hinted = SIDES.map(|side| !hints(layer, side).is_empty() && !done.contains(name, &layer.id, side));
            let linked = crate::remap_guides::has_links(layer);
            if !(linked || hinted.contains(&true)) || done.is_put_back(name, &layer.id) {
                continue;
            }
            let Some(was) = prev.layers.iter().find(|was| was.id == layer.id) else { continue };
            if Kept::is_all(was, layer) {
                continue;
            }
            let kept = compare(was, layer);
            let mut report = RemapReport::default();
            let guides = if linked { crate::remap_guides::follow_in_layer(was, layer, &kept, name, &mut report) } else { None };
            let hints = follow_hints(was, layer, &kept, name, hinted, done.overlap, &mut report);
            upkeep.add(name, &layer.id, report);
            if guides.is_none() && hints.is_none() {
                continue;
            }
            let mut out = guides.unwrap_or_else(|| layer.clone());
            if let Some(hints) = hints {
                set_hints(&mut out, hints);
            }
            found.push((nth, out));
        }
        if !found.is_empty() {
            edits.push((i, found));
        }
    }
    for (i, found) in edits {
        if let Some(mut glyph) = new.glyphs.get_mut_at(i) {
            for (nth, layer) in found {
                if let Some(slot) = glyph.layers.get_mut(nth) {
                    *slot = layer;
                }
            }
        }
    }
}

/// A node as a guide link names it: the index of its shape and of the node in it.
pub type ShapeNode = (usize, usize);

/// `new` with its hints on the nodes they were on in `old`, the same layer of glyph `glyph` halfway through an edit, on both its
/// sides; `None` when nothing needs to change. Which node is which is worked out: a node keeps its id through every change of its
/// path, and one that was made anew is found by its place.
pub fn remap_layer(old: &Layer, new: &Layer, glyph: &str, mode: RemapMode, report: &mut RemapReport) -> Option<Layer> {
    let hinted = SIDES.map(|side| !hints(new, side).is_empty());
    if !hinted.contains(&true) || Kept::is_all(old, new) {
        return None;
    }
    let found = follow_hints(old, new, &Kept::worked_out(old, new), glyph, hinted, mode == RemapMode::OverlapRemoval, report)?;
    let mut out = new.clone();
    set_hints(&mut out, found);
    Some(out)
}

/// `layer` with each closed path's nodes listed from where the same path of `like`, another layer of
/// the glyph, has them ([`Path::list_like`]) and its hint references renumbered to match, so that a
/// node reference of its hints names the corresponding node of `like`. The paths go together by their
/// place among the paths, as node references count them, whatever other shapes stand between them.
/// Paths with another number of nodes stay as they are, and so does a layer with more hints than are
/// read.
pub fn listed_like<'a>(layer: &'a Layer, like: &Layer) -> Cow<'a, Layer> {
    let theirs = paths(like);
    let turned = |(p, q): (&&Path, &&Path)| p.closed && q.closed && p.nodes.len() == q.nodes.len() && p.start() != q.start();
    if std::ptr::eq(layer, like) || layer.info.hints.len() > MAX_LAYER_HINTS || !paths(layer).iter().zip(&theirs).any(turned) {
        return Cow::Borrowed(layer);
    }
    let mut out = layer.clone();
    let mut turns = Vec::with_capacity(theirs.len());
    let own = out.shapes.iter_mut().filter_map(|s| match s {
        Shape::Path(p) => Some(p),
        _ => None,
    });
    for (p, q) in own.zip(theirs) {
        let first = p.counterpart(0, q).unwrap_or(0);
        turns.push(if p.list_like(q) { first } else { 0 });
    }
    let found = step_by_step(layer, &out, LayerSide::Foreground, Way::Turns(&turns), "", &mut RemapReport::default());
    if let Some(hints) = found {
        out.info.hints = hints;
    }
    Cow::Owned(out)
}

/// The hints of `side` of `new` renumbered for an edit that replaced or renumbered whole paths of
/// that side and left the other paths' nodes as they were: `paths` holds the new index of each old
/// path (paths only, in shape order), `None` for a replaced one. `old` is the layer before the edit
/// and `new` must still hold the side's hints as they were. `None` when nothing needs to change.
pub fn renumber_side(old: &Layer, new: &Layer, side: LayerSide, glyph: &str, paths: &[Option<usize>], report: &mut RemapReport) -> Option<Layer> {
    let mut found = [None, None];
    let slot = found.get_mut(usize::from(side == LayerSide::Background))?;
    *slot = Some(step_by_step(old, new, side, Way::Paths(paths), glyph, report)?);
    let mut out = new.clone();
    set_hints(&mut out, found);
    Some(out)
}

/// The hints of `side` of `new` where they are those of `old`, one by one, and `way` says where the nodes went.
fn step_by_step(old: &Layer, new: &Layer, side: LayerSide, way: Way<'_>, glyph: &str, report: &mut RemapReport) -> Option<Vec<Hint>> {
    if hints(old, side) != hints(new, side) {
        return None;
    }
    let (was, now) = (Drawn::of(old, side), Drawn::of(new, side));
    let step = Step { was: &was, now: &now, way, created: None };
    let pairs = was.hints.iter().map(|hint| Some((&step, hint))).collect();
    after_steps(&now, pairs, &place(glyph, new, side), report)
}

/// Whether the node references of `hint` are kept by this module when the hint sits on a layer
/// side whose shapes are `shapes`: PostScript hints, TrueType instructions, and corner and cap
/// components, segment components and brushes on a path. Other hints (attachments on anything
/// else) are left to the command.
pub fn follows_nodes(hint: &Hint, shapes: &[Shape]) -> bool {
    if crate::ps::is_ps(hint) || crate::tt::is_tt(hint) {
        return true;
    }
    let shape = match corner_hint(hint) {
        Ok(Some(c)) => match c.target {
            CornerTarget::Node { shape, .. } | CornerTarget::Intersection { shape, .. } => shape,
        },
        _ => match attach::attachment(hint) {
            Ok(Some(a)) => a.origin().0,
            _ => return false,
        },
    };
    matches!(shapes.get(shape), Some(Shape::Path(_)))
}

fn hints(layer: &Layer, side: LayerSide) -> &[Hint] {
    match side {
        LayerSide::Foreground => &layer.info.hints,
        LayerSide::Background => layer.info.background.as_ref().map(|b| b.hints.as_slice()).unwrap_or_default(),
    }
}

fn set_hints(layer: &mut Layer, [front, back]: [Option<Vec<Hint>>; 2]) {
    if let Some(hints) = front {
        layer.info.hints = hints;
    }
    if let Some(hints) = back
        && let Some(background) = layer.info.background.as_mut()
    {
        background.hints = hints;
    }
}

/// A side of a layer in messages.
fn place(glyph: &str, layer: &Layer, side: LayerSide) -> String {
    match side {
        LayerSide::Foreground => format!("glyph `{glyph}`, layer `{}`", layer.id),
        LayerSide::Background => format!("glyph `{glyph}`, background of layer `{}`", layer.id),
    }
}

/// The hints of each of the `sides` of `now` on the nodes they were on in `was`; `None` for a side where nothing needs to change,
/// and for both when neither does.
fn follow_hints(
    was: &Layer,
    now: &Layer,
    kept: &Kept<'_>,
    glyph: &str,
    sides: [bool; 2],
    overlap: bool,
    report: &mut RemapReport,
) -> Option<[Option<Vec<Hint>>; 2]> {
    if !sides.contains(&true) {
        return None;
    }
    let before = hints_before(was, now);
    let (old, new) = (SIDES.map(|side| Drawn::of(was, side)), SIDES.map(|side| Drawn::of(now, side)));
    let mut found = [None, None];
    for ((((to, asked), drawn), pairs), out) in SIDES.into_iter().zip(sides).zip(&new).zip(&before).zip(&mut found) {
        if !asked {
            continue;
        }
        let created = overlap.then(|| drawn.created(kept, to));
        let mut steps =
            SIDES.into_iter().zip(&old).map(|(from, was)| Step { was, now: drawn, way: Way::Kept { kept, from, to }, created: created.as_deref() });
        let (Some(front), Some(back)) = (steps.next(), steps.next()) else { continue };
        let pairs = pairs.iter().map(|there| {
            let (side, at) = (*there)?;
            let step = if side == LayerSide::Foreground { &front } else { &back };
            Some((step, step.was.hints.get(at)?))
        });
        *out = after_steps(drawn, pairs.collect(), &place(glyph, now, to), report);
    }
    found.iter().any(Option::is_some).then_some(found)
}

/// The hints of `now` after the edit: `pairs` has for each of them how to follow it and the hint it was, `None` for one that
/// stands. `None` when nothing changes.
fn after_steps(now: &Drawn<'_>, pairs: Vec<Option<(&Step<'_>, &Hint)>>, place: &str, report: &mut RemapReport) -> Option<Vec<Hint>> {
    if now.hints.len() > MAX_LAYER_HINTS {
        return None;
    }
    let mut local = RemapReport::default();
    let mut found: Vec<Next> = now
        .hints
        .iter()
        .zip(pairs)
        .map(|(hint, pair)| match pair {
            Some((step, old)) => step.follow(old, hint, &mut local),
            None => Next::Stands,
        })
        .collect();
    let goes = |next: &Next| matches!(next, Next::Goes(_));
    if found.iter().any(goes) {
        // A triple hint that lost a member is no longer one: the others stay as plain Stem instructions.
        let groups = triples(now);
        let broken: BTreeSet<u32> = found.iter().enumerate().filter(|(_, next)| goes(next)).filter_map(|(i, _)| groups.get(&i).copied()).collect();
        for (i, (next, hint)) in found.iter_mut().zip(now.hints).enumerate() {
            if goes(next) || !groups.get(&i).is_some_and(|group| broken.contains(group)) {
                continue;
            }
            let mut hint = hint.clone();
            if let Next::Becomes(value) = next {
                hint.value = value.clone();
            }
            let Some(Ok(mut stem)) = TtInstruction::from_hint(i, &hint, &now.order) else { continue };
            if let TtKind::Stem { triple, .. } = &mut stem.kind {
                *triple = None;
            }
            *next = Next::Becomes(stem.to_hint(hint.family, &now.order).value);
        }
    }
    let out: Vec<Hint> = found
        .into_iter()
        .zip(now.hints)
        .filter_map(|(next, hint)| match next {
            Next::Stands => Some(hint.clone()),
            Next::Becomes(value) => {
                let mut hint = hint.clone();
                hint.value = value;
                Some(hint)
            }
            Next::Goes(why) => {
                local.removed.push(format!("{place}: {why}"));
                None
            }
        })
        .collect();
    if out == now.hints {
        return None;
    }
    report.add(local);
    Some(out)
}

/// Which triple hint each Stem instruction belongs to that is part of one, by its index among the hints.
fn triples(drawn: &Drawn<'_>) -> HashMap<usize, u32> {
    let hints = drawn.hints.iter().enumerate();
    let mut found: Vec<(usize, TtInstruction)> =
        hints.filter_map(|(i, hint)| Some((i, TtInstruction::from_hint(i, hint, &drawn.order)?.ok()?))).collect();
    crate::tt::number_triples(found.iter_mut().map(|(_, instruction)| instruction));
    let group = |kind: &TtKind| match kind {
        TtKind::Stem { triple, .. } => *triple,
        _ => None,
    };
    found.iter().filter_map(|(i, instruction)| Some((*i, group(&instruction.kind)?))).collect()
}

/// What becomes of a hint.
enum Next {
    Stands,
    Becomes(Value),
    /// It is removed, with what the person is told.
    Goes(String),
}

/// A side of a layer as its hints name what is on it.
struct Drawn<'a> {
    shapes: &'a [Shape],
    hints: &'a [Hint],
    order: NodeOrder,
    /// The shape index of each path.
    slots: Vec<usize>,
}

/// An on-curve node and its place.
type Spot = (NodeRef, f64, f64);

impl<'a> Drawn<'a> {
    fn of(layer: &'a Layer, side: LayerSide) -> Drawn<'a> {
        let shapes = layer.parts(side).shapes;
        Drawn { shapes, hints: hints(layer, side), order: NodeOrder::of_shapes(shapes), slots: slots(shapes) }
    }

    fn path(&self, path: usize) -> Option<&'a Path> {
        match self.shapes.get(*self.slots.get(path)?)? {
            Shape::Path(path) => Some(path),
            _ => None,
        }
    }

    fn node(&self, r: NodeRef) -> Option<&'a Node> {
        self.path(r.path)?.nodes.get(r.node)
    }

    /// The node that the numbers of a shape and of a node in it name in a file.
    fn read(&self, shape: usize, node: usize) -> Option<NodeRef> {
        let path = self.slots.binary_search(&shape).ok()?;
        Some(self.order.to_model(NodeRef::new(path, node)))
    }

    /// The numbers that name a node in a file, by its shape.
    fn stored(&self, r: NodeRef) -> Option<(usize, usize)> {
        let r = self.order.to_file(r);
        Some((*self.slots.get(r.path)?, r.node))
    }

    /// The on-curve nodes on this side, `side`, that an edit made.
    fn created(&self, kept: &Kept<'_>, side: LayerSide) -> Vec<Spot> {
        let mut found = Vec::new();
        for (path, shape) in self.slots.iter().enumerate() {
            let Some(Shape::Path(drawn)) = self.shapes.get(*shape) else { continue };
            let nodes = drawn.nodes.iter().enumerate().filter(|(i, node)| node.on_curve() && kept.is_new(side, *shape, *i));
            found.extend(nodes.map(|(i, node)| (NodeRef::new(path, i), node.x, node.y)));
        }
        found
    }
}

/// How it is known where the nodes went.
#[derive(Clone, Copy)]
enum Way<'a> {
    /// By comparing the layers: from the one side to the other.
    Kept { kept: &'a Kept<'a>, from: LayerSide, to: LayerSide },
    /// The new index of each old path, `None` for a replaced one. The nodes of the others stay as they were.
    Paths(&'a [Option<usize>]),
    /// How many places on the nodes of each path went, round its list. The paths stay in their order.
    Turns(&'a [usize]),
}

/// A side of a layer before an edit and one after it, and how what was on the first came to the second.
struct Step<'a> {
    was: &'a Drawn<'a>,
    now: &'a Drawn<'a>,
    way: Way<'a>,
    /// The nodes the edit made, where it removes overlaps: one that was on a node that is gone goes to the nearest of them.
    created: Option<&'a [Spot]>,
}

impl Step<'_> {
    /// Where the node that `r` named is, in the model's order: `Some(None)` when it is gone, `None` when it named none.
    fn locate(&self, r: NodeRef) -> Option<Option<NodeRef>> {
        let path = self.was.path(r.path)?;
        path.nodes.get(r.node)?;
        let now = match self.way {
            Way::Kept { kept, from, to } => {
                let there = self.was.slots.get(r.path).and_then(|shape| kept.node(from, *shape, r.node)).filter(|(side, ..)| *side == to);
                there.and_then(|(_, shape, node)| Some(NodeRef::new(self.now.slots.binary_search(&shape).ok()?, node)))
            }
            Way::Paths(paths) => paths.get(r.path).copied().flatten().map(|path| NodeRef::new(path, r.node)),
            Way::Turns(turns) => {
                let turned = r.node + turns.get(r.path).copied().unwrap_or(0);
                turned.checked_rem(path.nodes.len()).map(|node| NodeRef::new(r.path, node))
            }
        };
        Some(now.filter(|r| self.now.node(*r).is_some()))
    }

    /// Where the shape at index `shape` is; `None` when it is gone.
    fn shape(&self, shape: usize) -> Option<usize> {
        match self.way {
            Way::Kept { kept, from, to } => kept.shape(from, shape).filter(|(side, _)| *side == to).map(|(_, shape)| shape),
            Way::Paths(_) | Way::Turns(_) => Some(shape),
        }
    }

    /// [`Step::locate`], with the same number in the file for a reference that named nothing.
    fn after(&self, r: NodeRef) -> Option<NodeRef> {
        self.locate(r).unwrap_or_else(|| Some(self.now.order.to_model(self.was.order.to_file(r))))
    }

    fn follow(&self, old: &Hint, hint: &Hint, report: &mut RemapReport) -> Next {
        if crate::ps::is_ps(hint) {
            return self.ps(old, hint, report).map_or(Next::Stands, Next::Becomes);
        }
        if crate::tt::is_tt(hint) {
            return self.tt(old, hint, report).unwrap_or(Next::Stands);
        }
        self.attached(old, hint, report).unwrap_or(Next::Stands)
    }

    /// The hint `hint`, which was `old`: read as numbers of the old drawing, an end that says what it said is the one to follow.
    fn ps(&self, old: &Hint, hint: &Hint, report: &mut RemapReport) -> Option<Value> {
        let read = |hint: &Hint, order: &NodeOrder| PsHint::from_hint(0, hint, order)?.ok();
        let (old, left) = (read(old, &self.was.order)?, read(hint, &self.was.order)?);
        let mut next = read(hint, &self.now.order)?;
        let horizontal = next.horizontal;
        let mut follow = |old: Edge, left: Edge| {
            let (Edge::Node(r), Edge::Node(is)) = (old, left) else { return None };
            if r != is {
                return None;
            }
            if let Some(now) = self.after(r) {
                return Some(Edge::Node(now));
            }
            let node = self.was.node(r)?;
            report.unlinked += 1;
            Some(Edge::Value(if horizontal { node.y } else { node.x }))
        };
        if let Some(edge) = follow(old.origin, left.origin) {
            next.origin = edge;
        }
        if let Some(edge) = old.other.zip(left.other).and_then(|(old, left)| follow(old, left)) {
            next.other = Some(edge);
        }
        Some(next.to_hint(hint.family, &self.now.order).value)
    }

    fn tt(&self, old: &Hint, hint: &Hint, report: &mut RemapReport) -> Option<Next> {
        let read = |hint: &Hint, order: &NodeOrder| TtInstruction::from_hint(0, hint, order)?.ok();
        let (old, left) = (read(old, &self.was.order)?, read(hint, &self.was.order)?);
        let mut next = read(hint, &self.now.order)?;
        let mut gone = Vec::new();
        let mut follow = |old: TtPoint, left: TtPoint, now: &mut TtPoint| {
            if old != left {
                return;
            }
            match self.point_after(old) {
                Some((after, anew)) => {
                    report.moved += usize::from(anew);
                    *now = after;
                }
                None => gone.push(point_text(&old)),
            }
        };
        follow(old.target, left.target, &mut next.target);
        for (old, left, now) in [(old.origin, left.origin, &mut next.origin), (old.other, left.other, &mut next.other)] {
            if let (Some(old), Some(left), Some(now)) = (old, left, now) {
                follow(old, left, now);
            }
        }
        if !gone.is_empty() {
            let (kind, points) = (kind_name(&next.kind), gone.join(", "));
            return Some(Next::Goes(format!("the {kind} instruction on {points} was removed: its node is gone")));
        }
        Some(Next::Becomes(next.to_hint(hint.family, &self.now.order).value))
    }

    /// A corner, cap or segment component or a brush.
    fn attached(&self, old: &Hint, hint: &Hint, report: &mut RemapReport) -> Option<Next> {
        let (old, left) = (Attached::of(old)?, Attached::of(hint)?);
        if old.target != left.target {
            return None;
        }
        let goes = |on: String, what: &str| Some(Next::Goes(format!("the {} `{}` on {on} was removed: its {what} is gone", left.noun, left.name)));
        let point = match old.target {
            CornerTarget::Node { shape, node } => match self.was.shapes.get(shape)? {
                Shape::Path(_) => TtPoint::Node(self.was.read(shape, node)?),
                _ => {
                    return match self.shape(shape) {
                        Some(now) if now == shape => None,
                        Some(now) => with_origin(hint, &[now, node]),
                        None => goes(format!("shape {shape}"), "shape"),
                    };
                }
            },
            CornerTarget::Intersection { shape, node, other_shape, other_node } => {
                TtPoint::Intersection { a: self.was.read(shape, node)?, b: self.was.read(other_shape, other_node)? }
            }
        };
        let named = match point {
            TtPoint::Node(r) => self.locate(r).is_some(),
            TtPoint::Intersection { a, b } => self.locate(a).is_some() && self.locate(b).is_some(),
            TtPoint::Lsb | TtPoint::Rsb => false,
        };
        if !named {
            return None;
        }
        let Some((after, anew)) = self.point_after(point) else { return goes(point_text(&point), "node") };
        let origin = match after {
            TtPoint::Node(r) => {
                let (shape, node) = self.now.stored(r)?;
                vec![shape, node]
            }
            TtPoint::Intersection { a, b } => {
                let ((shape, node), (other_shape, other_node)) = (self.now.stored(a)?, self.now.stored(b)?);
                vec![shape, node, other_shape, other_node]
            }
            TtPoint::Lsb | TtPoint::Rsb => return None,
        };
        let same = match old.target {
            CornerTarget::Node { shape, node } => origin == [shape, node],
            CornerTarget::Intersection { shape, node, other_shape, other_node } => origin == [shape, node, other_shape, other_node],
        };
        if same {
            return None;
        }
        report.moved += usize::from(anew);
        with_origin(hint, &origin)
    }

    /// `p` after the edit, and whether it moved to a node the edit made; `None` when it is gone.
    fn point_after(&self, p: TtPoint) -> Option<(TtPoint, bool)> {
        let anew = |x: f64, y: f64| {
            let from = |(_, nx, ny): &Spot| (nx - x).hypot(ny - y);
            let nearest = self.created?.iter().min_by(|a, b| from(a).total_cmp(&from(b)))?;
            Some((TtPoint::Node(nearest.0), true))
        };
        match p {
            TtPoint::Lsb | TtPoint::Rsb => Some((p, false)),
            TtPoint::Node(r) => match self.after(r) {
                Some(now) => Some((TtPoint::Node(now), false)),
                None => self.was.node(r).and_then(|node| anew(node.x, node.y)),
            },
            TtPoint::Intersection { a, b } => {
                let stays = |r: NodeRef| self.locate(r).is_none_or(|now| now == Some(r));
                if self.created.is_some() && !(stays(a) && stays(b)) {
                    let (x, y) = self.intersection(a, b)?;
                    return anew(x, y);
                }
                Some((TtPoint::Intersection { a: self.after(a)?, b: self.after(b)? }, false))
            }
        }
    }

    /// Where the segments that ended at `a` and `b` crossed, by their chords; the middle of the two
    /// end nodes when the chords are parallel.
    fn intersection(&self, a: NodeRef, b: NodeRef) -> Option<(f64, f64)> {
        let chord = |r: NodeRef| -> Option<((f64, f64), (f64, f64))> {
            let path = self.was.path(r.path)?;
            let end = path.nodes.get(r.node)?;
            let len = path.nodes.len();
            let start = (1..len).map(|k| (r.node + len - k) % len).filter_map(|i| path.nodes.get(i)).find(|n| n.on_curve())?;
            Some(((start.x, start.y), (end.x, end.y)))
        };
        let ((x1, y1), (x2, y2)) = chord(a)?;
        let ((x3, y3), (x4, y4)) = chord(b)?;
        let d = (x1 - x2) * (y3 - y4) - (y1 - y2) * (x3 - x4);
        if d.abs() < PARALLEL {
            return Some(((x2 + x4) / 2.0, (y2 + y4) / 2.0));
        }
        let t = ((x1 - x3) * (y3 - y4) - (y1 - y3) * (x3 - x4)) / d;
        let p = (x1 + t * (x2 - x1), y1 + t * (y2 - y1));
        (p.0.is_finite() && p.1.is_finite()).then_some(p)
    }
}

/// `hint` with the numbers of `origin` as its origin, written as the one it has.
fn with_origin(hint: &Hint, origin: &[usize]) -> Option<Next> {
    let mut value = hint.value.clone();
    let Value::Dict(d) = &mut value else { return None };
    let origin = Syntax::of(d.get("origin")).indexes(origin);
    put(d, "origin", origin);
    Some(Next::Becomes(value))
}

/// A corner, cap or segment component or a brush: its glyph and kind for messages, and what its origin names. A cap, segment
/// component or brush names one node.
struct Attached {
    name: String,
    noun: &'static str,
    target: CornerTarget,
}

impl Attached {
    fn of(hint: &Hint) -> Option<Attached> {
        if let Ok(Some(corner)) = corner_hint(hint) {
            return Some(Attached { name: corner.name, noun: "corner component", target: corner.target });
        }
        let attachment = attach::attachment(hint).ok()??;
        let (shape, node) = attachment.origin();
        let noun = match attachment {
            attach::Attachment::Cap(_) => "cap component",
            attach::Attachment::Segment(_) => "segment component",
            attach::Attachment::Brush(_) => "brush",
        };
        Some(Attached { name: attachment.name().to_string(), noun, target: CornerTarget::Node { shape, node } })
    }
}

fn kind_name(kind: &TtKind) -> &'static str {
    match kind {
        TtKind::Snap { .. } => "Snap",
        TtKind::Stem { .. } => "Stem",
        TtKind::Shift => "Shift",
        TtKind::Interpolate => "Interpolate",
        TtKind::Delta { .. } => "Delta",
    }
}

fn point_text(p: &TtPoint) -> String {
    match p {
        TtPoint::Node(r) => format!("node ({}, {})", r.path, r.node),
        TtPoint::Intersection { a, b } => format!("the intersection ({}, {}, {}, {})", a.path, a.node, b.path, b.node),
        TtPoint::Lsb => "lsb".to_string(),
        TtPoint::Rsb => "rsb".to_string(),
    }
}

/// The shape index of each path among `shapes`.
pub(crate) fn slots(shapes: &[Shape]) -> Vec<usize> {
    shapes.iter().enumerate().filter_map(|(i, s)| matches!(s, Shape::Path(_)).then_some(i)).collect()
}

/// The layer's paths in shape order, as node references count them.
fn paths(layer: &Layer) -> Vec<&Path> {
    layer
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) => Some(p),
            _ => None,
        })
        .collect()
}
