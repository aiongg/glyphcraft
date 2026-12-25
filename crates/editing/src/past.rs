//! The selection over edits, undo and redo.
//!
//! A selection names things by their number in the layer, so it holds for one drawing. [`Past`] keeps what was selected
//! in each drawing of a glyph while the document's history has that drawing, and undo and redo bring it back. After any
//! other change the numbers are looked for again in the new drawing ([`carried`]); what can't be told apart is dropped.
//!
//! A drawing is known by the glyph and the list of masters (which hold the global guides) that the font shares with the
//! steps of its history. Each tab of the window has a [`Past`] of its own. Nothing in the engine refers to a selection
//! (decision 0004).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak};

use glyphcraft_engine::Session;
use glyphcraft_engine::hinting::certain_nodes;
use glyphcraft_engine::hinting::ps::is_ps;
use glyphcraft_engine::model::{Glyph, Guide, Hint, Layer, LayerSide, Master, Shape};
use glyphcraft_tools::attachment::is_selectable;
use glyphcraft_tools::{GuideRef, GuideScope, Selection};

use crate::target::Target;

/// Most drawings whose selection is kept; the oldest go first.
const MAX_STATES: usize = 2_000;
/// Most selected things in all of them.
const MAX_KEPT_ITEMS: usize = 500_000;
/// Most comparisons to find the selected things of one kind again; with more to compare, those are no longer selected.
const MAX_COMPARED: usize = 4_000_000;

/// What was selected in one drawing.
#[derive(Clone, Debug)]
struct State {
    document: u64,
    target: Target,
    glyph: Weak<Glyph>,
    masters: Weak<Vec<Master>>,
    selection: Selection,
    focus: Option<Vec<usize>>,
    /// Its target has had this drawing ever since it was last selected in: it has not come back, it was there all along.
    newest: bool,
}

impl State {
    fn is_of(&self, seen: &Seen) -> bool {
        std::ptr::eq(self.glyph.as_ptr(), Arc::as_ptr(&seen.glyph))
            && std::ptr::eq(self.masters.as_ptr(), Arc::as_ptr(&seen.masters))
            && self.document == seen.document
            && self.target == seen.target
    }

    /// The history no longer has the drawing.
    fn is_gone(&self) -> bool {
        self.glyph.strong_count() == 0 || self.masters.strong_count() == 0
    }
}

/// The drawing a selection's numbers are of, and the selection as it was last seen there.
#[derive(Clone, Debug)]
struct Seen {
    document: u64,
    target: Target,
    glyph: Arc<Glyph>,
    masters: Arc<Vec<Master>>,
    selection: Selection,
    focus: Option<Vec<usize>>,
    /// What was selected for the drawing a command is about to make ([`Past::expect_next`]).
    next: Option<Selection>,
}

impl Seen {
    /// `target` as it is drawn in the active document.
    fn of(session: &Session, target: &Target, selection: &Selection, focus: Option<&Vec<usize>>) -> Option<Self> {
        let doc = session.active()?;
        let glyph = Arc::clone(doc.font.glyph(&target.glyph)?);
        layer_of(&glyph, target)?;
        Some(Self {
            document: doc.id,
            target: target.clone(),
            glyph,
            masters: Arc::clone(&doc.font.masters),
            selection: selection.clone(),
            focus: focus.cloned(),
            next: None,
        })
    }
}

/// The selections of the drawings the history has, and the drawing the current selection is of.
#[derive(Clone, Debug, Default)]
pub struct Past {
    states: Vec<State>,
    now: Option<Seen>,
}

impl Past {
    /// Brings `selection` and `focus`, which are of `target`, in line with the font as it is now, and remembers them for
    /// it. Call it before a command runs and after it. `target` is what is edited now, or `None` for nothing.
    ///
    /// - The same drawing: they stay.
    /// - A drawing that came back (undo, redo, a cancelled drag): they are what they were in it, also when its target was
    ///   not shown at that moment.
    /// - The drawing a command made that said what is selected ([`Past::expect_next`]): the selection is that.
    /// - Another drawing of the same target: they are looked for again, unless they were replaced since the last call.
    /// - Another target: they stay as the caller set them.
    /// - Another document: they are what they were when it was left, or empty.
    ///
    /// Returns whether it changed them.
    pub fn follow(&mut self, session: &Session, target: Option<&Target>, selection: &mut Selection, focus: &mut Option<Vec<usize>>) -> bool {
        self.look(session);
        let Some(mut seen) = target.and_then(|target| Seen::of(session, target, selection, focus.as_ref())) else {
            self.now = None;
            return false;
        };
        let elsewhere = self.now.as_ref().is_some_and(|was| was.document != seen.document);
        let was = self.now.take().filter(|was| was.document == seen.document && was.target == seen.target);
        if let Some(was) = &was
            && Arc::ptr_eq(&was.glyph, &seen.glyph)
            && Arc::ptr_eq(&was.masters, &seen.masters)
        {
            if was.next.as_ref() == Some(&*selection) {
                self.now = Some(Seen { focus: seen.focus, ..was.clone() });
                return false;
            }
            self.note(&seen);
            self.now = Some(seen);
            return false;
        }
        let kept = self.states.iter().rev().find(|state| state.is_of(&seen)).filter(|state| elsewhere || !state.newest);
        let given = was.as_ref().is_some_and(|was| was.next.as_ref() == Some(&*selection));
        if let Some(kept) = kept {
            if !given {
                seen.selection.clone_from(&kept.selection);
            }
            seen.focus.clone_from(&kept.focus);
        } else if let Some(was) = &was {
            if !given && was.selection == *selection {
                seen.selection = carried(was, &seen);
            }
            if was.focus == *focus {
                seen.focus = carried_focus(was, &seen);
            }
        } else if elsewhere {
            (seen.selection, seen.focus) = (Selection::new(), None);
        }
        let changed = seen.selection != *selection || seen.focus != *focus;
        selection.clone_from(&seen.selection);
        focus.clone_from(&seen.focus);
        self.note(&seen);
        self.now = Some(seen);
        changed
    }

    /// Marks the drawings the active document does not have now: when one is there again, undo, redo or a cancelled drag
    /// brought it back. [`Past::follow`] looks too; without it, call this before and after each command, also for a
    /// selection that does not show.
    pub fn look(&mut self, session: &Session) {
        let Some(doc) = session.active() else { return };
        for state in self.states.iter_mut().filter(|state| state.newest && state.document == doc.id) {
            state.newest = std::ptr::eq(state.masters.as_ptr(), Arc::as_ptr(&doc.font.masters))
                && doc.font.glyph(&state.target.glyph).is_some_and(|glyph| std::ptr::eq(state.glyph.as_ptr(), Arc::as_ptr(glyph)));
        }
    }

    /// `selection` replaces the current one, and its numbers are of the drawing the next command makes. What was selected
    /// until now stays the selection of the drawing as it is. [`Past::settle`] ends the wait.
    pub fn expect_next(&mut self, selection: Selection) {
        if let Some(now) = &mut self.now {
            now.next = Some(selection);
        }
    }

    /// The command [`Past::expect_next`] waited for has run or failed. When it made no other drawing, `selection` is again
    /// what it was before.
    pub fn settle(&mut self, selection: &mut Selection) {
        if let Some(now) = &mut self.now
            && now.next.take().is_some_and(|next| next == *selection)
        {
            selection.clone_from(&now.selection);
        }
    }

    /// The selection a command returned stands, also when it made no other drawing: the next [`Past::follow`] takes it.
    pub fn accept(&mut self) {
        if let Some(now) = &mut self.now {
            now.next = None;
        }
    }

    /// Another target is about to be edited.
    pub fn leave(&mut self) {
        self.now = None;
    }

    /// The glyph as it was when the selection was last in line with it.
    pub fn glyph(&self) -> Option<&Arc<Glyph>> {
        self.now.as_ref().map(|now| &now.glyph)
    }

    /// Keeps the selection on glyph `old` after it was renamed `new`. The drawings before that keep the old name, under
    /// which undo brings them back.
    pub fn rename_glyph(&mut self, old: &str, new: &str) {
        if let Some(now) = &mut self.now
            && now.target.glyph == old
        {
            now.target.glyph = new.to_string();
        }
    }

    fn note(&mut self, seen: &Seen) {
        let mut known = false;
        for state in &mut self.states {
            if state.is_of(seen) {
                known = true;
                state.newest = true;
                state.selection.clone_from(&seen.selection);
                state.focus.clone_from(&seen.focus);
            } else if state.newest && state.document == seen.document && state.target == seen.target {
                state.newest = false;
            }
        }
        if known {
            return;
        }
        self.states.retain(|state| !state.is_gone());
        self.states.push(State {
            document: seen.document,
            target: seen.target.clone(),
            glyph: Arc::downgrade(&seen.glyph),
            masters: Arc::downgrade(&seen.masters),
            selection: seen.selection.clone(),
            focus: seen.focus.clone(),
            newest: true,
        });
        let mut items = 0_usize;
        let mut fits = |state: &State| {
            items = items.saturating_add(state.selection.len()).saturating_add(state.focus.as_ref().map_or(0, Vec::len));
            items <= MAX_KEPT_ITEMS
        };
        let kept = self.states.iter().rev().take(MAX_STATES).map_while(|state| fits(state).then_some(())).count();
        let extra = self.states.len().saturating_sub(kept);
        self.states.drain(..extra);
    }
}

fn layer_of<'g>(glyph: &'g Glyph, target: &Target) -> Option<&'g Layer> {
    glyph.layers.iter().find(|layer| layer.id == target.layer)
}

/// Where the nodes `points` of layer `layer` of `old` are in the same layer of `new`; `None` unless all are found.
pub fn found_again(
    old: &Arc<Glyph>,
    new: &Arc<Glyph>,
    layer: &str,
    side: LayerSide,
    points: &BTreeSet<(usize, usize)>,
) -> Option<BTreeSet<(usize, usize)>> {
    if Arc::ptr_eq(old, new) {
        return Some(points.clone());
    }
    let layer_in = |glyph: &Arc<Glyph>| glyph.layers.iter().position(|l| l.id == layer);
    let (was, now) = (old.layers.get(layer_in(old)?)?, new.layers.get(layer_in(new)?)?);
    let found = certain_nodes(was.parts(side).shapes, now.parts(side).shapes, points);
    points.iter().map(|at| found.get(at).copied()).collect()
}

/// What `was` had selected, with the numbers it has in `now`, another drawing of the same target. What is gone or can't
/// be told from something else is left out. An anchor keeps its name.
fn carried(was: &Seen, now: &Seen) -> Selection {
    let selection = &was.selection;
    if selection.is_empty() {
        return Selection::new();
    }
    let (Some(old), Some(new)) = (layer_of(&was.glyph, &was.target), layer_of(&now.glyph, &now.target)) else { return Selection::new() };
    let side = was.target.side;
    let (from, to) = (old.parts(side), new.parts(side));
    let before = |(shape, node): (usize, usize)| -> Option<(usize, usize)> {
        let Some(Shape::Path(path)) = from.shapes.get(shape) else { return None };
        Some((shape, node.checked_sub(1).or_else(|| path.nodes.len().checked_sub(1))?))
    };
    let mut wanted = selection.points.clone();
    for &[a, m, b, n] in &selection.intersections {
        wanted.extend([Some((a, m)), before((a, m)), Some((b, n)), before((b, n))].into_iter().flatten());
    }
    let nodes = certain_nodes(from.shapes, to.shapes, &wanted);
    // A crossing names a segment by the node it ends at, so the node before it has to be the same one too.
    let segment = |end: (usize, usize)| {
        let (start, now) = (nodes.get(&before(end)?)?, *nodes.get(&end)?);
        let Some(Shape::Path(path)) = to.shapes.get(now.0) else { return None };
        let left = now.1.checked_sub(1).or_else(|| path.nodes.len().checked_sub(1))?;
        (*start == (now.0, left)).then_some(now)
    };
    let crossing = |&[a, m, b, n]: &[usize; 4]| {
        let (one, other) = (segment((a, m))?, segment((b, n))?);
        Some([one.0, one.1, other.0, other.1])
    };
    let in_scope =
        |scope: GuideScope| selection.guides.iter().filter(|guide| guide.scope == scope).map(|guide| guide.index).collect::<BTreeSet<usize>>();
    let guides = |scope: GuideScope, old: &[Guide], new: &[Guide]| {
        places(old, new, &in_scope(scope), |_, _| true).into_values().map(move |index| GuideRef { scope, index }).collect::<Vec<_>>()
    };
    let (old_master, new_master) = (master_guides(&was.masters, old), master_guides(&now.masters, new));
    Selection {
        points: selection.points.iter().filter_map(|at| nodes.get(at).copied()).collect(),
        shapes: places(from.shapes, to.shapes, &selection.shapes, same_kind).into_values().collect(),
        anchors: selection.anchors.clone(),
        guides: guides(GuideScope::Local, from.guides, to.guides).into_iter().chain(guides(GuideScope::Global, old_master, new_master)).collect(),
        annotations: places(from.annotations, to.annotations, &selection.annotations, |a, b| a.kind == b.kind).into_values().collect(),
        hints: carried_hints(old, new, side, &selection.hints),
        intersections: selection.intersections.iter().filter_map(crossing).collect(),
    }
}

/// The path focus of `was`, with the numbers its paths have in `now`; `None` when none is left.
fn carried_focus(was: &Seen, now: &Seen) -> Option<Vec<usize>> {
    let focus: BTreeSet<usize> = was.focus.as_ref()?.iter().copied().collect();
    let (old, new) = (layer_of(&was.glyph, &was.target)?, layer_of(&now.glyph, &now.target)?);
    let side = was.target.side;
    let left: BTreeSet<usize> = places(old.parts(side).shapes, new.parts(side).shapes, &focus, same_kind).into_values().collect();
    (!left.is_empty()).then(|| left.into_iter().collect())
}

fn master_guides<'m>(masters: &'m [Master], layer: &Layer) -> &'m [Guide] {
    masters.iter().find(|master| master.id == layer.master).map(|master| master.guides.as_slice()).unwrap_or_default()
}

/// Selected hints have two kinds of numbers: a corner component or another attachment its place in the layer's list, a
/// PostScript hint its place among the PostScript hints alone. A number that names an attachment is one.
fn carried_hints(old: &Layer, new: &Layer, side: LayerSide, wanted: &BTreeSet<usize>) -> BTreeSet<usize> {
    let kind = |a: &&Hint, b: &&Hint| a.kind() == b.kind();
    let (attached, ps): (BTreeSet<usize>, BTreeSet<usize>) = wanted.iter().partition(|&&i| is_selectable(old, i));
    let all = |layer| hints_of(layer, side).iter().collect::<Vec<&Hint>>();
    let of_ps = |layer| hints_of(layer, side).iter().filter(|hint| is_ps(hint)).collect::<Vec<&Hint>>();
    let attached = places(&all(old), &all(new), &attached, kind).into_values().filter(|&i| is_selectable(new, i));
    let ps = places(&of_ps(old), &of_ps(new), &ps, kind).into_values().filter(|&i| !is_selectable(new, i));
    attached.chain(ps).collect()
}

fn hints_of(layer: &Layer, side: LayerSide) -> &[Hint] {
    match side {
        LayerSide::Foreground => &layer.info.hints,
        LayerSide::Background => layer.info.background.as_ref().map(|background| background.hints.as_slice()).unwrap_or_default(),
    }
}

/// Whether a shape can be the other one after a change.
fn same_kind(a: &Shape, b: &Shape) -> bool {
    match (a, b) {
        (Shape::Component(a), Shape::Component(b)) => a.glyph == b.glyph,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// Where the things `wanted` of the list `old` are in `new`: at the same place when the list is as long as before and has
/// the same thing there; else where the one thing equal to it is; else at the same place, when the list is as long as
/// before and has there something `alike` that was not in it.
fn places<T: PartialEq>(old: &[T], new: &[T], wanted: &BTreeSet<usize>, alike: impl Fn(&T, &T) -> bool) -> BTreeMap<usize, usize> {
    let as_long = old.len() == new.len();
    let searches = wanted.len().saturating_mul(old.len().saturating_add(new.len())) <= MAX_COMPARED;
    let only = |list: &[T], thing: &T| {
        let mut equal = list.iter().enumerate().filter(|(_, other)| *other == thing).map(|(i, _)| i);
        equal.next().filter(|_| equal.next().is_none())
    };
    let place = |i: usize| {
        let thing = old.get(i)?;
        let there = new.get(i).filter(|_| as_long);
        if there == Some(thing) {
            return Some(i);
        }
        if !searches {
            return None;
        }
        if only(old, thing).is_some()
            && let Some(now) = only(new, thing)
        {
            return Some(now);
        }
        there.filter(|now| alike(thing, now) && !old.contains(now)).map(|_| i)
    };
    wanted.iter().filter_map(|&i| Some((i, place(i)?))).collect()
}
