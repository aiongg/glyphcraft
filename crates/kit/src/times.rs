//! How long the parts of the window take in each frame, for scripts that try the app (`app.times`). Nothing is measured
//! before the first time a script asks.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The most runs of one part that are kept.
const MOST: usize = 20_000;

thread_local! {
    static TIMES: RefCell<Option<BTreeMap<&'static str, Vec<Duration>>>> = const { RefCell::new(None) };
}

/// Runs `run` and notes how long it took as `name`. What runs inside it counts for both.
pub fn timed<R>(name: &'static str, run: impl FnOnce() -> R) -> R {
    if TIMES.with_borrow(Option::is_none) {
        return run();
    }
    let start = Instant::now();
    let done = run();
    note(name, start.elapsed());
    done
}

pub fn note(name: &'static str, took: Duration) {
    TIMES.with_borrow_mut(|times| {
        if let Some(runs) = times.as_mut().map(|times| times.entry(name).or_default()).filter(|runs| runs.len() < MOST) {
            runs.push(took);
        }
    });
}

/// How long each run took since the last call, the shortest first. The first call starts it.
pub fn take() -> BTreeMap<&'static str, Vec<Duration>> {
    let mut times = TIMES.with_borrow_mut(|times| times.replace(BTreeMap::new())).unwrap_or_default();
    times.values_mut().for_each(|runs| runs.sort_unstable());
    times
}
