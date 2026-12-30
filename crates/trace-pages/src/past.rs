//! The steps of Undo in the window. A step holds the whole state; what did not change is shared with the others.

use crate::rows::Picks;
use crate::work::State;

const MOST: usize = 100;
/// The most steps kept that hold pictures of pages of their own.
const MOST_HEAVY: usize = 12;

#[derive(Clone, Default)]
pub struct Held {
    pub state: State,
    pub picks: Picks,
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
