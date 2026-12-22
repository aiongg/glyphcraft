//! Work budgets of the binary checks that run over every glyph of a font. A check that spends its
//! budget keeps what it found so far and records one skip saying where it stopped; it never
//! aborts the run.

use read_fonts::tables::glyf::bytecode::HintErrorKind;
use skrifa::outline::{DrawError, OutlinePen};

/// Work units one check may spend drawing one font's glyphs: one per draw plus one per pen
/// command the draw emits. A 65,535-glyph font of 200-point outlines drawn twice needs about
/// 26 million.
pub(crate) const MAX_DRAW_WORK: usize = 100_000_000;
/// What a hinted draw that ran out of the TrueType interpreter's own allowance is charged: the
/// interpreter runs up to a million instructions before it gives up, none of which reach the pen.
const INTERPRETER_RUN: usize = 1_000_000;
/// Charstring operations counted as one work unit: most are numbers and take far less time than a pen command.
const OPS_PER_UNIT: usize = 4;
/// Most operations the charstring reader runs for one glyph before it gives up.
const CHARSTRING_RUN: usize = 1_000_000;
/// Drawing and hint operations the CFF hinting checks may read from one font's charstrings.
pub(crate) const MAX_CHARSTRING_EVENTS: usize = 20_000_000;

/// The budgets a [`crate::BinaryCtx`] gives its checks; tests lower them to reach them on small
/// fonts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorkLimits {
    pub draw_work: usize,
    pub charstring_events: usize,
}

impl Default for WorkLimits {
    fn default() -> Self {
        Self { draw_work: MAX_DRAW_WORK, charstring_events: MAX_CHARSTRING_EVENTS }
    }
}

/// The work units one run of a charstring takes, from the `ops` operations counted beforehand; `None` when they could not
/// be counted, which is charged as the longest run there is.
pub(crate) fn charstring_units(ops: Option<usize>) -> usize {
    ops.unwrap_or(CHARSTRING_RUN).min(CHARSTRING_RUN) / OPS_PER_UNIT
}

/// The draw budget of one check on one font.
pub(crate) struct DrawBudget {
    limit: usize,
    left: usize,
}

impl DrawBudget {
    pub(crate) fn new(limit: usize) -> Self {
        Self { limit, left: limit }
    }

    pub(crate) fn spent(&self) -> bool {
        self.left == 0
    }

    /// Charges one draw that emitted `commands` pen commands and ended in `result`.
    pub(crate) fn charge<T>(&mut self, commands: usize, result: &Result<T, DrawError>) {
        let interpreter = match result {
            Err(DrawError::HintingFailed(e)) if e.kind == HintErrorKind::ExceededExecutionBudget => INTERPRETER_RUN,
            _ => 0,
        };
        let cost = commands.saturating_add(1).saturating_add(interpreter);
        self.left = self.left.saturating_sub(cost);
    }

    /// Charges `units` of work that reaches no pen: what running a glyph's charstring takes
    /// ([`crate::BinaryCtx::charstring_work`]).
    pub(crate) fn charge_units(&mut self, units: usize) {
        self.left = self.left.saturating_sub(units);
    }

    /// The skip reason of a check that stopped before glyph `gid` of `total`.
    pub(crate) fn stopped(&self, gid: u32, total: u32) -> String {
        format!(
            "the check stopped before glyph {gid} of {total}: drawing the glyphs before it used up its work budget of {} drawing operations",
            self.limit
        )
    }
}

/// A pen that counts the commands it is given and discards them.
#[derive(Default)]
pub(crate) struct CountingPen {
    pub commands: usize,
}

impl CountingPen {
    /// The count so far, and a fresh start for the next draw.
    pub(crate) fn take(&mut self) -> usize {
        std::mem::take(&mut self.commands)
    }

    fn tick(&mut self) {
        self.commands = self.commands.saturating_add(1);
    }
}

impl OutlinePen for CountingPen {
    fn move_to(&mut self, _: f32, _: f32) {
        self.tick();
    }
    fn line_to(&mut self, _: f32, _: f32) {
        self.tick();
    }
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
        self.tick();
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.tick();
    }
    fn close(&mut self) {
        self.tick();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_is_spent_by_draws_and_their_commands() {
        let mut b = DrawBudget::new(10);
        b.charge::<()>(4, &Ok(()));
        assert!(!b.spent());
        b.charge::<()>(3, &Err(DrawError::Malformed));
        assert!(!b.spent());
        b.charge::<()>(usize::MAX, &Ok(()));
        assert!(b.spent());
        assert!(b.stopped(3, 9).contains("before glyph 3 of 9"));
    }
}
