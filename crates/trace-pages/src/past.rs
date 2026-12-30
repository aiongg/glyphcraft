//! The steps of Undo in the window. A step holds the whole state; what did not change is shared with the others.

use crate::numbers::Outlines;
use crate::rows::Picks;
use crate::work::State;

const MOST: usize = 100;
/// The most steps kept that hold pictures of pages of their own.
const MOST_HEAVY: usize = 12;

#[derive(Clone, Default)]
pub struct Held {
    pub state: State,
    pub picks: Picks,
    pub outlines: Outlines,
    /// The page shown.
    pub sheet: Option<u64>,
}

struct Step {
    held: Held,
    group: u64,
    heavy: bool,
}

#[derive(Default)]
pub struct Past {
    back: Vec<Step>,
    ahead: Vec<Step>,
}

impl Past {
    /// Notes what was there before a step. The jobs of one group are one step.
    pub fn note(&mut self, before: Held, group: u64, heavy: bool) {
        self.ahead.clear();
        if self.back.last().is_some_and(|last| last.group == group) {
            return;
        }
        self.back.push(Step { held: before, group, heavy });
        while self.back.len() > MOST || self.back.iter().filter(|step| step.heavy).count() > MOST_HEAVY {
            self.back.remove(0);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.back.is_empty()
    }

    pub fn last_group(&self) -> Option<u64> {
        self.back.last().map(|step| step.group)
    }

    /// The state before the last step (`back`) or after it, in exchange for the one now.
    pub fn go(&mut self, back: bool, now: Held) -> Option<Held> {
        let (from, to) = if back { (&mut self.back, &mut self.ahead) } else { (&mut self.ahead, &mut self.back) };
        let Step { held, group, heavy } = from.pop()?;
        to.push(Step { held: now, group, heavy });
        Some(held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(sheet: u64) -> Held {
        Held { sheet: Some(sheet), ..Held::default() }
    }

    /// Files added together are one step; a new step after Undo ends what could be made again.
    #[test]
    fn steps_go_back_and_forward_by_group() {
        let mut past = Past::default();
        past.note(at(1), 1, true);
        past.note(at(2), 1, true);
        past.note(at(3), 2, false);
        let sheet = |held: Option<Held>| held.and_then(|held| held.sheet);
        assert_eq!(sheet(past.go(true, at(4))), Some(3));
        assert_eq!(sheet(past.go(true, at(3))), Some(1));
        assert_eq!(sheet(past.go(true, at(1))), None);
        assert_eq!(sheet(past.go(false, at(1))), Some(3));
        past.note(at(3), 3, false);
        assert_eq!(sheet(past.go(false, at(5))), None);
    }
}
