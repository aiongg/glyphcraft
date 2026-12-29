//! Undo for the text of a tab: what was typed, cut or pasted in its lines. The font's own steps are the engine's; each step
//! here keeps the number of the font step that was the newest then, so that both are taken back in the order they happened.

use std::collections::BTreeMap;

use super::Line;
use super::tab::{Camera, Caret, Place};

/// The most steps a tab keeps, and the most letters all of them hold together.
const MAX_STEPS: usize = 500;
const MAX_HELD: usize = 1_000_000;

/// What a step comes back to.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stood {
    pub caret: Caret,
    /// Where the selection began.
    pub from: Option<Caret>,
    /// Kept where a letter was exchanged.
    pub seen: Option<Seen>,
}

/// The open letter, and where the page was looked at.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seen {
    pub open: Option<Place>,
    pub camera: Option<Camera>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Letters one after the other: a word is one step.
    Typed,
    /// Letters taken out one after the other.
    Deleted,
    /// Another letter took the place of the open one, or letters were put beside it. Undo takes it back with every tool,
    /// not only while one types.
    Exchanged,
    /// A step of its own.
    Other,
}

#[derive(Clone, Debug)]
struct Step {
    kind: Kind,
    /// The first line that changed, and the changed lines before and after.
    first: usize,
    old: Vec<Line>,
    new: Vec<Line>,
    before: Stood,
    after: Stood,
    font_step: u64,
}

impl Step {
    fn held(&self) -> usize {
        self.old.iter().chain(&self.new).map(|line| line.letters.len()).sum()
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Past {
    back: Vec<Step>,
    forth: Vec<Step>,
    /// The cursor was put somewhere, or a master was chosen: what is typed next begins a step.
    rested: bool,
}

/// The letters are the same. What the placeholders show doesn't count, nor do size and master, which are not typed.
fn same(a: &[Line], b: &[Line]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.letters.len() == b.letters.len()
                && a.placeholders == b.placeholders
                && a.letters.iter().zip(&b.letters).enumerate().all(|(at, (one, other))| one == other || a.placeholders.contains(&at))
        })
}

/// The masters of the single letters of `line`, which takes the place of `now`: the letters before and behind the change keep
/// the master they are shown in now.
fn carried(line: &Line, now: &Line) -> BTreeMap<usize, String> {
    let front = line.letters.iter().zip(&now.letters).take_while(|(a, b)| a == b).count();
    let shorter = line.letters.len().min(now.letters.len());
    let back = line.letters.iter().rev().zip(now.letters.iter().rev()).take(shorter.saturating_sub(front)).take_while(|(a, b)| a == b).count();
    let (behind, behind_now) = (line.letters.len().saturating_sub(back), now.letters.len().saturating_sub(back));
    let between = line.own.range(front..behind.max(front)).map(|(at, master)| (*at, master.clone()));
    let kept = now.own.iter().filter_map(|(at, master)| {
        let place = if *at < front { Some(*at) } else { at.checked_sub(behind_now).map(|after| after.saturating_add(behind)) };
        Some((place?, master.clone()))
    });
    between.chain(kept).collect()
}

/// Puts `want` in place of `have`, which begins at line `first`. `false` when something else stands there.
fn swap(lines: &mut Vec<Line>, first: usize, have: &[Line], want: &[Line]) -> bool {
    let end = first.saturating_add(have.len());
    let Some(there) = lines.get(first..end).filter(|there| same(there, have)) else { return false };
    let mut want = want.to_vec();
    for ((line, now), then) in want.iter_mut().zip(there).zip(have) {
        (line.master, line.size) = (now.master.clone(), now.size);
        if now.own != then.own {
            line.own = carried(line, now);
        }
    }
    lines.splice(first..end, want);
    true
}

/// The first changed line, and the changed lines of both.
fn difference(old: &[Line], new: &[Line]) -> Option<(usize, Vec<Line>, Vec<Line>)> {
    let first = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (old.get(first..)?, new.get(first..)?);
    let last = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    let (old, new) = (old.get(..old.len().saturating_sub(last))?, new.get(..new.len().saturating_sub(last))?);
    (!old.is_empty() || !new.is_empty()).then(|| (first, old.to_vec(), new.to_vec()))
}

/// Whether what was typed after `before` begins a new word: a space stands before it, and it is none itself.
fn begins_word(lines: &[Line], before: Caret) -> bool {
    let letter = |at: Option<usize>| lines.get(before.line)?.letters.get(at?).map(String::as_str);
    letter(before.at.checked_sub(1)) == Some("space") && letter(Some(before.at)).is_some_and(|letter| letter != "space")
}

impl Past {
    /// What is typed next is a step of its own.
    pub fn rest(&mut self) {
        self.rested = true;
    }

    /// The newest step of the font is `font_step` now. A letter whose exchange was taken back before is not exchanged again
    /// by Redo: something else was changed since.
    pub fn font_changed(&mut self, font_step: u64) {
        self.rest();
        if self.forth.last().is_some_and(|step| step.kind == Kind::Exchanged && step.font_step < font_step) {
            self.forth.clear();
        }
    }

    /// Whether the step that Undo or Redo comes to exchanged a letter.
    pub fn exchanged(&self, undo: bool) -> bool {
        let steps = if undo { &self.back } else { &self.forth };
        steps.last().is_some_and(|step| step.kind == Kind::Exchanged)
    }

    /// Notes a change that has been made: the lines before and after it, and the cursor.
    pub fn note(&mut self, kind: Kind, mut old: Vec<Line>, mut before: Stood, new: &[Line], after: Caret, font_step: u64) {
        if old == new {
            return;
        }
        let goes_on = !std::mem::take(&mut self.rested)
            && self.forth.is_empty()
            && before.from.is_none()
            && match kind {
                Kind::Typed => !begins_word(new, before.caret),
                Kind::Deleted => true,
                Kind::Exchanged | Kind::Other => false,
            };
        let last = self.back.last().filter(|last| goes_on && last.kind == kind && last.font_step == font_step && last.after.caret == before.caret);
        if let Some(last) = last
            && swap(&mut old, last.first, &last.new, &last.old)
        {
            before = last.before;
            self.back.pop();
        }
        self.forth.clear();
        if let Some((first, old, new)) = difference(&old, new) {
            let after = Stood { caret: after, ..Stood::default() };
            self.back.push(Step { kind, first, old, new, before, after, font_step });
        }
        let mut held: usize = self.back.iter().map(Step::held).sum();
        while self.back.len() > 1 && (self.back.len() > MAX_STEPS || held > MAX_HELD) {
            held = held.saturating_sub(self.back.remove(0).held());
        }
    }

    /// Whether Undo takes back something typed before it takes back `font`, the step of the font it would come to here.
    pub fn can_undo(&self, font: Option<u64>) -> bool {
        self.back.last().is_some_and(|step| font.is_none_or(|font| step.font_step >= font))
    }

    /// Whether Redo brings back something typed before `font`, the step of the font it would bring back here.
    pub fn can_redo(&self, font: Option<u64>) -> bool {
        self.forth.last().is_some_and(|step| font.is_none_or(|font| step.font_step < font))
    }

    /// `seen`: what one sees now, which Redo comes back to.
    pub fn undo(&mut self, lines: &mut Vec<Line>, seen: Seen) -> Option<Stood> {
        let mut step = self.back.pop()?;
        if !swap(lines, step.first, &step.new, &step.old) {
            *self = Past::default();
            return None;
        }
        let stood = step.before;
        step.after.seen = stood.seen.and(Some(seen));
        self.forth.push(step);
        Some(stood)
    }

    pub fn redo(&mut self, lines: &mut Vec<Line>) -> Option<Stood> {
        let step = self.forth.pop()?;
        if !swap(lines, step.first, &step.old, &step.new) {
            *self = Past::default();
            return None;
        }
        let stood = step.after;
        self.back.push(step);
        Some(stood)
    }

    /// Every letter the steps hold, for a glyph that is renamed.
    pub fn letters(&mut self) -> impl Iterator<Item = &mut String> {
        self.back.iter_mut().chain(&mut self.forth).flat_map(|step| step.old.iter_mut().chain(&mut step.new)).flat_map(|line| &mut line.letters)
    }
}
