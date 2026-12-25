//! The selection over edits, undo and redo.
//!
//! A selection names things by their number in the layer, so it holds for one drawing. [`Past`] keeps a record for each
//! undo step: what was selected before it and after it. When undo or redo changes the open letter or its global guides,
//! the record says what is selected; when it changes neither, the selection stays as it is. After any other change the
//! same things are selected, by their ids ([`Held`]), and what is gone is not.
//!
//! The engine numbers the steps and tells what happened to them (`glyphcraft_engine::undo_steps`); nothing in it refers
//! to a selection (decision 0004). A window has one [`Past`]. Records belong to the tab the step was made in, and what a
//! tab that does not show had selected waits in its [`Parked`].

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Glyph, Guide, Layer, Master};
use glyphcraft_engine::undo_steps::StepChange;
use glyphcraft_tools::{Held, Selection};

use crate::target::Target;

/// Most steps whose selections are kept; the oldest go first.
const MAX_RECORDS: usize = 2_000;
/// Most selected things in all of them.
const MAX_KEPT_ITEMS: usize = 500_000;

/// What is selected in a target, by its numbers there.
#[derive(Clone, Debug, PartialEq)]
struct Selected {
    target: Target,
    selection: Selection,
    focus: Option<Vec<usize>>,
    /// The placed image is selected.
    image: bool,
}

/// The selection of the window or of a headless session, which [`Past::follow`] keeps in line.
pub struct Live<'a> {
    pub selection: &'a mut Selection,
    /// The paths whose nodes alone show.
    pub focus: &'a mut Option<Vec<usize>>,
    /// Whether the placed image is selected.
    pub image: &'a mut bool,
}

impl Selected {
    fn items(&self) -> usize {
        self.selection.len().saturating_add(self.focus.as_ref().map_or(0, Vec::len))
    }
}

/// What was selected around one undo step; `None` where that is not known.
#[derive(Clone, Debug)]
struct StepRecord {
    document: u64,
    /// The tab the step was made in.
    tab: Option<u64>,
    before: Option<Selected>,
    after: Option<Selected>,
}

/// Keeps `now` as what is selected on one side of a step. What was selected in another target stays: its numbers still
/// hold there.
fn renew(side: &mut Option<Selected>, now: Option<Selected>) {
    if let Some(now) = now
        && side.as_ref().is_none_or(|kept| kept.target == now.target)
    {
        *side = Some(now);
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
    image: bool,
    /// What was selected for the drawing a command is about to make ([`Past::expect_next`]).
    next: Option<Selection>,
    /// How far the documents' lists of what happened to their steps were read when this was seen.
    read: u64,
    /// The name the glyph had until the command that ran last renamed it.
    old_name: Option<String>,
}

impl Seen {
    /// `target` as it is drawn in the active document.
    fn of(session: &Session, target: &Target, live: &Live<'_>, read: u64) -> Option<Self> {
        let doc = session.active()?;
        let glyph = Arc::clone(doc.font.glyph(&target.glyph)?);
        layer_of(&glyph, target)?;
        Some(Self {
            document: doc.id,
            target: target.clone(),
            glyph,
            masters: Arc::clone(&doc.font.masters),
            selection: live.selection.clone(),
            focus: live.focus.clone(),
            image: *live.image,
            next: None,
            read,
            old_name: None,
        })
    }

    /// What is selected, under the name the glyph had before the last command.
    fn selected(&self) -> Selected {
        let mut target = self.target.clone();
        if let Some(name) = &self.old_name {
            target.glyph.clone_from(name);
        }
        Selected { target, selection: self.selection.clone(), focus: self.focus.clone(), image: self.image }
    }

    /// What is selected here and the focus, with the numbers they have in `now`, a drawing of the same target. A focus none of whose
    /// paths is left is none.
    fn brought_to(&self, now: &Seen) -> (Selection, Option<Vec<usize>>) {
        if self.is_drawn_as(now) {
            return (self.selection.clone(), self.focus.clone());
        }
        let (Some(old), Some(new)) = (layer_of(&self.glyph, &self.target), layer_of(&now.glyph, &now.target)) else {
            return (Selection::new(), None);
        };
        let side = self.target.side;
        let held = Held::of(&self.selection, old, side, master_guides(&self.masters, old));
        let focus = self.focus.as_ref().map(|paths| Held::of_paths(paths, old, side).paths_on(new, side));
        (held.on(new, side, master_guides(&now.masters, new)), focus.filter(|paths| !paths.is_empty()))
    }

    /// Whether `now`, the same target, has the same glyph and global guides.
    fn is_drawn_as(&self, now: &Seen) -> bool {
        let same_glyph = Arc::ptr_eq(&self.glyph, &now.glyph) || self.glyph == now.glyph;
        let guides = |seen: &Seen| layer_of(&seen.glyph, &seen.target).map(|layer| master_guides(&seen.masters, layer).to_vec());
        same_glyph && (Arc::ptr_eq(&self.masters, &now.masters) || guides(self) == guides(now))
    }
}

/// A selection to bring back once its target is looked at.
#[derive(Clone, Debug)]
struct Back {
    document: u64,
    selected: Selected,
    why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    /// Steps were undone or redone.
    Travelled,
    /// The command took back steps. That its reply selects nothing says no more than that what it made is gone.
    Withdrew,
}

/// What a tab that does not show had selected ([`Past::park`]).
#[derive(Clone, Debug, Default)]
pub struct Parked(Option<Seen>);

impl Parked {
    /// [`Past::rename_glyph`], for a tab that does not show.
    pub fn rename_glyph(&mut self, new_name: impl Fn(&str) -> Option<String>) {
        rename(self.0.as_mut(), new_name);
    }
}

/// The selections around the undo steps, and the drawing the current selection is of.
#[derive(Clone, Debug, Default)]
pub struct Past {
    /// By the number of the step.
    records: BTreeMap<u64, StepRecord>,
    /// How far the documents' lists of what happened to their steps are read.
    read: u64,
    now: Option<Seen>,
    /// [`Past::now`] as it was when the running interaction began.
    began: Option<Seen>,
    /// What is selected again if it ends without a step: [`Past::began`], or what was selected since by a person or in
    /// another target.
    held: Option<Seen>,
    /// [`Past::held`] of an interaction that ended without a step, until the next [`Past::follow`].
    ended: Option<Seen>,
    back: Option<Back>,
    /// [`Past::back`] of a target that is not the one that shows, until other steps are made, undone or redone. It is brought back
    /// only when the window goes there for the step (`goes`), and not when a person does later.
    away: Option<Back>,
    goes: bool,
    /// The newest step, while what is selected after it is not known yet.
    open: Option<u64>,
}

impl Past {
    /// Brings `live`, which is of `target`, in line with the font as it is now. Call it before a command
    /// or an interaction and after it. `target` is what is edited now, or `None` for nothing; `tab` is the tab that shows.
    ///
    /// - An interaction ended without a step: they are what they were when it began, or what was selected last while it
    ///   ran. What its previews took away or returned is not a choice.
    /// - The glyph and its global guides are as before: they stay.
    /// - Undo or redo changed them: they are what they were then, when that is known.
    /// - A command changed them and said what is selected ([`Past::expect_next`]): the selection is that.
    /// - Anything else changed them: the same things are selected, unless they were replaced since the last call. The caller may
    ///   have given them the numbers of the font as it is now already.
    /// - Another target: they stay as the caller set them.
    /// - Another document: they are emptied, unless they were replaced since the last call.
    ///
    /// Returns whether it changed them.
    pub fn follow(&mut self, session: &Session, tab: Option<u64>, target: Option<&Target>, live: Live<'_>) -> bool {
        self.read_steps(session, tab);
        let ended = self.ended.take();
        let is_here = |back: &Back| {
            let active = session.active().map(|doc| doc.id);
            Some(back.document) == active && Some(&back.selected.target) == target
        };
        if let Some(back) = self.back.take_if(|back| !is_here(back)) {
            self.away = Some(back);
        }
        let mut back = self.back.take();
        if self.goes && back.is_none() {
            back = self.away.take_if(|back| is_here(back));
            self.goes = back.is_none();
        }
        let was = self.now.take();
        let Some(mut seen) = target.and_then(|target| Seen::of(session, target, &live, self.read)) else {
            return false;
        };
        let Live { selection, focus, image } = live;
        let as_it_was = was.as_ref().is_some_and(|was| was.selection == *selection);
        let elsewhere = was.as_ref().is_some_and(|was| was.document != seen.document);
        let was = was.filter(|was| was.document == seen.document && was.target == seen.target);
        // Where the drawing is another one, what was selected and in focus with the numbers of that.
        let brought = was.as_ref().filter(|was| !was.is_drawn_as(&seen)).map(|was| was.brought_to(&seen));
        let untouched = as_it_was || brought.as_ref().is_some_and(|(brought, _)| *brought == *selection);
        let same_focus = was.as_ref().is_some_and(|was| was.focus == *focus) || brought.as_ref().is_some_and(|(_, brought)| *brought == *focus);
        let given = was.as_ref().is_some_and(|was| was.next.as_ref() == Some(&*selection));
        let back = back.filter(|back| back.document == seen.document && back.selected.target == seen.target);
        let kept = was.as_ref().is_some_and(|was| given || (untouched && same_focus && was.image == *image));
        let chosen = self.began.is_some() && !kept;
        // The last preview may have looked as at the start, and what an earlier one took away is not selected any more. A
        // tab that was parked when the interaction began may have been seen in an older drawing.
        let ended = ended.filter(|held| kept && held.document == seen.document && held.target == seen.target);
        let ended = ended.map(|held| (held.brought_to(&seen), held.image));
        match (was, back) {
            (Some(was), _) if given && was.is_drawn_as(&seen) => {
                // Still waiting for the command: what was selected until now is kept.
                let mut before = was.selection;
                if let Some(((selection, paths), of_image)) = ended {
                    before = selection;
                    (seen.focus, seen.image) = (paths, of_image);
                }
                let changed = seen.focus != *focus || seen.image != *image;
                focus.clone_from(&seen.focus);
                *image = seen.image;
                self.now = Some(Seen { selection: before, next: was.next, ..seen });
                return changed;
            }
            _ if ended.is_some() => {
                if let Some(((selection, paths), of_image)) = ended {
                    if !given {
                        seen.selection = selection;
                    }
                    (seen.focus, seen.image) = (paths, of_image);
                }
            }
            (Some(was), _) if was.is_drawn_as(&seen) => {}
            (_, Some(Back { selected, why, .. })) => {
                if !given || why == Why::Withdrew {
                    (seen.selection, seen.image) = (selected.selection, selected.image);
                }
                seen.focus = selected.focus;
            }
            (Some(_), None) => {
                let (selected, paths) = brought.unwrap_or_default();
                if !given && untouched {
                    seen.selection = selected;
                }
                if same_focus {
                    seen.focus = paths;
                }
            }
            (None, None) => {
                if elsewhere && untouched {
                    (seen.selection, seen.focus, seen.image) = (Selection::new(), None, false);
                }
            }
        }
        let changed = seen.selection != *selection || seen.focus != *focus || seen.image != *image;
        selection.clone_from(&seen.selection);
        focus.clone_from(&seen.focus);
        *image = seen.image;
        if let Some(record) = self.open.take().and_then(|step| self.records.get_mut(&step))
            && record.tab == tab
            && record.document == seen.document
        {
            record.after = Some(seen.selected());
            self.limit();
        }
        if chosen {
            self.held = Some(seen.clone());
        }
        self.now = Some(seen);
        changed
    }

    /// Reads what happened to the undo steps since the last call and renews their records. [`Past::follow`] reads too;
    /// call this after a command when another target is edited than the selection is of.
    pub fn read_steps(&mut self, session: &Session, tab: Option<u64>) {
        if session.interaction().is_some() {
            if self.began.is_none() {
                self.began.clone_from(&self.now);
                self.held.clone_from(&self.now);
            }
            return;
        }
        let (began, held) = (self.began.take(), self.held.take());
        let start = began.as_ref().or(self.now.as_ref()).map(|seen| (seen.document, seen.read, seen.selected()));
        let active = session.active().map(|doc| doc.id);
        let (after, mut last) = (self.read, self.read);
        for doc in session.documents() {
            let changes = doc.step_changes(after);
            let Some(&(place, _)) = changes.last() else { continue };
            last = last.max(place);
            let known = !doc.step_changes_lost(after);
            // What was seen before other steps has the numbers of an older drawing: a parked tab, or a target that was left.
            let of_now = |seen: u64| !doc.step_changes_lost(seen) && doc.step_changes(seen).len() == changes.len();
            let start = start.as_ref().filter(|(document, seen, _)| known && *document == doc.id && of_now(*seen));
            let start = start.map(|(.., selected)| selected.clone());
            let back = self.replay(doc.id, tab, changes, start);
            if active == Some(doc.id) {
                (self.back, self.away, self.goes) = (back, None, false);
            }
        }
        if last > after {
            self.read = last;
            self.ended = None;
            if let Some(now) = &mut self.now {
                now.old_name = None;
            }
            self.records.retain(|&step, record| session.documents().iter().any(|doc| doc.id == record.document && doc.history.has_step(step)));
            self.limit();
        } else if self.back.is_none() && held.is_some() {
            self.ended = held;
        }
    }

    /// Goes through `changes` of document `document`, before which `current` was selected, and returns the selection they
    /// bring back.
    fn replay(&mut self, document: u64, tab: Option<u64>, changes: &[(u64, StepChange)], mut current: Option<Selected>) -> Option<Back> {
        let mut why = None;
        for &(_, change) in changes {
            // What is selected after a step that was just made is known at the end, for the last one.
            self.open = match change {
                StepChange::Made(step) => {
                    self.records.insert(step, StepRecord { document, tab, before: current.take(), after: None });
                    Some(step)
                }
                StepChange::FoldedInto(step) => {
                    current = None;
                    Some(step)
                }
                StepChange::Undone(_) | StepChange::Redone(_) | StepChange::Withdrawn(_) => None,
            };
            let (step, redone) = match change {
                StepChange::Undone(step) | StepChange::Withdrawn(step) => (step, false),
                StepChange::Redone(step) => (step, true),
                StepChange::Made(_) | StepChange::FoldedInto(_) => {
                    why = None;
                    continue;
                }
            };
            why = Some(if matches!(change, StepChange::Withdrawn(_)) { Why::Withdrew } else { Why::Travelled });
            current = self.records.get_mut(&step).filter(|record| record.tab == tab).and_then(|record| {
                let (left, reached) = if redone { (&mut record.before, &record.after) } else { (&mut record.after, &record.before) };
                renew(left, current.take());
                reached.clone()
            });
        }
        Some(Back { document, selected: current?, why: why? })
    }

    /// `selection` replaces the current one, and its numbers are of the drawing the next command makes. What was selected
    /// until now is what was selected before that command's step. [`Past::settle`] ends the wait.
    pub fn expect_next(&mut self, selection: Selection) {
        if let Some(now) = &mut self.now {
            now.next = Some(selection);
        }
    }

    /// Whether a selection was set for the command that runs next or just ran.
    pub fn expects(&self) -> bool {
        self.now.as_ref().is_some_and(|now| now.next.is_some())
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
        if let Some(now) = &mut self.now
            && let Some(next) = now.next.take()
        {
            now.selection = next;
        }
    }

    /// `live` is what a check left of the selection after [`Past::follow`]: nobody selected something else.
    pub fn checked(&mut self, live: &Live<'_>) {
        let Some(now) = &mut self.now else { return };
        let selection = if now.next.is_some() { now.next.get_or_insert_default() } else { &mut now.selection };
        selection.clone_from(live.selection);
        now.focus.clone_from(live.focus);
        now.image = *live.image;
    }

    /// The window goes to what the last undo or redo changed: what was selected there then is selected again.
    pub fn go_to_changed(&mut self) {
        self.goes = self.back.is_some() || self.away.is_some();
    }

    /// Another target is about to be edited.
    pub fn leave(&mut self, session: &Session, tab: Option<u64>) {
        self.read_steps(session, tab);
        self.now = None;
    }

    /// Another tab is about to show than `tab`, in which the steps up to now were made. `live` is what `tab` has selected;
    /// while an interaction runs it becomes what was selected before the previews.
    pub fn park(&mut self, session: &Session, tab: Option<u64>, live: Live<'_>) -> Parked {
        self.read_steps(session, tab);
        let held = self.held.take().or(self.ended.take());
        (self.began, self.ended, self.back, self.open) = (None, None, None, None);
        (self.away, self.goes) = (None, false);
        let now = self.now.take();
        let held = held.filter(|held| {
            let same = |now: &Seen| now.document == held.document && now.target == held.target;
            now.as_ref().is_some_and(|now| same(now) && now.next.is_none() && now.selection == *live.selection && now.focus == *live.focus)
        });
        let Some(held) = held else { return Parked(now) };
        live.selection.clone_from(&held.selection);
        live.focus.clone_from(&held.focus);
        *live.image = held.image;
        Parked(Some(held))
    }

    /// The placed image can't be selected any more: nobody selected something else.
    pub fn image_gone(&mut self) {
        if let Some(now) = &mut self.now {
            now.image = false;
        }
    }

    /// The tab that `parked` was taken from shows again.
    pub fn restore(&mut self, parked: Parked) {
        self.now = parked.0;
    }

    /// The glyph as it was when the selection was last in line with it.
    pub fn glyph(&self) -> Option<&Arc<Glyph>> {
        self.now.as_ref().map(|now| &now.glyph)
    }

    /// Keeps the selection on its glyph, to which the command that just ran gave the name `new_name` answers for the old one.
    /// What was selected before that command's step keeps the old name, under which undo brings the glyph back.
    pub fn rename_glyph(&mut self, new_name: impl Fn(&str) -> Option<String>) {
        rename(self.now.as_mut(), new_name);
    }

    /// Drops the records of the oldest steps while there are too many.
    fn limit(&mut self) {
        let items =
            |record: &StepRecord| [&record.before, &record.after].into_iter().flatten().fold(0_usize, |sum, side| sum.saturating_add(side.items()));
        let mut total = self.records.values().fold(0_usize, |sum, record| sum.saturating_add(items(record)));
        while self.records.len() > MAX_RECORDS || total > MAX_KEPT_ITEMS {
            let Some((_, oldest)) = self.records.pop_first() else { break };
            total = total.saturating_sub(items(&oldest));
        }
    }
}

fn rename(seen: Option<&mut Seen>, new_name: impl Fn(&str) -> Option<String>) {
    if let Some(seen) = seen
        && let Some(new) = new_name(&seen.target.glyph)
    {
        let was = std::mem::replace(&mut seen.target.glyph, new);
        seen.old_name.get_or_insert(was);
    }
}

fn layer_of<'g>(glyph: &'g Glyph, target: &Target) -> Option<&'g Layer> {
    glyph.layers.iter().find(|layer| layer.id == target.layer)
}

fn master_guides<'m>(masters: &'m [Master], layer: &Layer) -> &'m [Guide] {
    masters.iter().find(|master| master.id == layer.master).map(|master| master.guides.as_slice()).unwrap_or_default()
}
