//! How long the parts of the window take in each frame, for scripts that try the app (`app.times`) and for `--times`.
//! Nothing is measured before the first time somebody asks.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The most runs of one part that are kept.
const MOST: usize = 20_000;

/// The runs of one part.
#[derive(Default)]
pub struct Runs {
    /// By the clock: also what the thread waited while other programs had the processor.
    pub clock: Vec<Duration>,
    /// What the thread itself computed. Empty where the system doesn't say.
    pub own: Vec<Duration>,
}

/// The run in the middle, the one that only 5 % take longer than, and the longest, of runs in order.
pub fn spread(runs: &[Duration]) -> [Duration; 3] {
    let last = runs.len().saturating_sub(1);
    [runs.len() / 2, last * 95 / 100, last].map(|place| runs.get(place).copied().unwrap_or_default())
}

thread_local! {
    static TIMES: RefCell<Option<BTreeMap<&'static str, Runs>>> = const { RefCell::new(None) };
}

/// How long this thread has computed since it began.
#[cfg(unix)]
pub fn computed() -> Option<Duration> {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    Some(Duration::new(u64::try_from(now.tv_sec).ok()?, u32::try_from(now.tv_nsec).ok()?))
}

#[cfg(not(unix))]
pub fn computed() -> Option<Duration> {
    None
}

/// Runs `run` and notes how long it took as `name`. What runs inside it counts for both.
pub fn timed<R>(name: &'static str, run: impl FnOnce() -> R) -> R {
    if TIMES.with_borrow(Option::is_none) {
        return run();
    }
    let (start, before) = (Instant::now(), computed());
    let done = run();
    let own = computed().zip(before).map(|(now, before)| now.saturating_sub(before));
    note(name, start.elapsed(), own);
    done
}

/// Notes a run of `name`: how long it took by the clock, and how long the thread computed in it.
pub fn note(name: &'static str, clock: Duration, own: Option<Duration>) {
    TIMES.with_borrow_mut(|times| {
        if let Some(runs) = times.as_mut().map(|times| times.entry(name).or_default()).filter(|runs| runs.clock.len() < MOST) {
            runs.clock.push(clock);
            runs.own.extend(own);
        }
    });
}

/// How long each run took since the last call, the shortest first. The first call starts it.
pub fn take() -> BTreeMap<&'static str, Runs> {
    let mut times = TIMES.with_borrow_mut(|times| times.replace(BTreeMap::new())).unwrap_or_default();
    for runs in times.values_mut() {
        runs.clock.sort_unstable();
        runs.own.sort_unstable();
    }
    times
}
