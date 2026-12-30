//! How far a long step is, for whoever waits for it.
//!
//! [`with`] runs work and is told a share from 0 to 1 that never falls. The steps of this crate say how far they are
//! ([`at`]) and which share of the whole a part of them is ([`part`]). Outside [`with`] both do nothing.

use std::cell::RefCell;
use std::rc::Rc;

struct Scope {
    report: Rc<dyn Fn(f64)>,
    from: f64,
    to: f64,
    told: f64,
}

thread_local! {
    static NOW: RefCell<Option<Scope>> = const { RefCell::new(None) };
}

/// Puts back what was there before, after a panic too.
struct Restore(Option<Scope>);

impl Drop for Restore {
    fn drop(&mut self) {
        let before = self.0.take();
        NOW.with(|now| *now.borrow_mut() = before);
    }
}

/// Runs `work` on this thread and tells `report` how far it is.
pub fn with<T>(report: impl Fn(f64) + 'static, work: impl FnOnce() -> T) -> T {
    let scope = Scope { report: Rc::new(report), from: 0.0, to: 1.0, told: -1.0 };
    let _restore = Restore(NOW.with(|now| now.borrow_mut().replace(scope)));
    work()
}

/// Says that `share` of the part under way is done.
pub fn at(share: f64) {
    let tell = NOW.with(|now| {
        let mut now = now.borrow_mut();
        let scope = now.as_mut()?;
        let whole = scope.from + share.clamp(0.0, 1.0) * (scope.to - scope.from);
        // A step of less than a hundredth is not seen.
        (whole >= scope.told + 0.01 || (whole >= 1.0 && scope.told < 1.0)).then(|| {
            scope.told = whole;
            (Rc::clone(&scope.report), whole)
        })
    });
    if let Some((report, whole)) = tell {
        report(whole);
    }
}

/// `done` of `all` things.
pub fn of(done: usize, all: usize) {
    at(done as f64 / all.max(1) as f64);
}

/// Runs a part of the work that is the share from `from` to `to` of what is under way.
pub fn part<T>(from: f64, to: f64, work: impl FnOnce() -> T) -> T {
    let set = |range: (f64, f64)| {
        NOW.with(|now| {
            if let Some(scope) = now.borrow_mut().as_mut() {
                (scope.from, scope.to) = range;
            }
        });
    };
    let Some(before) = NOW.with(|now| now.borrow().as_ref().map(|scope| (scope.from, scope.to))) else { return work() };
    let along = |share: f64| before.0 + share * (before.1 - before.0);
    set((along(from), along(to)));
    let out = work();
    at(1.0);
    set(before);
    out
}
