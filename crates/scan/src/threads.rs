//! Long work shared among threads. What comes out is the same with any number of them.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Most threads for one piece of work.
const MOST: usize = 8;
/// Steps of arithmetic that are worth a thread.
const FEW: usize = 1 << 19;

/// Threads that help now, in the whole program: several letters can be drawn at once, each on a thread of its own.
static BUSY: AtomicUsize = AtomicUsize::new(0);

/// Threads that may help the one that asks, until this is dropped.
struct Helpers(usize);

impl Helpers {
    /// For work in so many parts.
    fn take(parts: usize) -> Helpers {
        static CORES: OnceLock<usize> = OnceLock::new();
        if cfg!(target_arch = "wasm32") || parts < 2 {
            return Helpers(0);
        }
        let most = CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, usize::from)).saturating_sub(1);
        let wanted = parts.min(MOST) - 1;
        let mut got = 0;
        // It always gives a number, so it cannot fail.
        let _ = BUSY.try_update(Ordering::Relaxed, Ordering::Relaxed, |busy| {
            got = wanted.min(most.saturating_sub(busy));
            Some(busy + got)
        });
        Helpers(got)
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        BUSY.fetch_sub(self.0, Ordering::Relaxed);
    }
}

/// `work` for each of `count`, in their order.
pub(crate) fn beside<T: Send>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let helpers = Helpers::take(count);
    let next = AtomicUsize::new(0);
    let own = || {
        let mut out = Vec::new();
        for _ in 0..count {
            let n = next.fetch_add(1, Ordering::Relaxed);
            if n >= count {
                break;
            }
            out.push((n, work(n)));
        }
        out
    };
    let mut all: Vec<(usize, T)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..helpers.0).map(|_| scope.spawn(own)).collect();
        let mut all = own();
        for thread in threads {
            match thread.join() {
                Ok(part) => all.extend(part),
                // Whoever asked for the work hears of it.
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        all
    });
    all.sort_by_key(|one| one.0);
    all.into_iter().map(|one| one.1).collect()
}

/// `work` for each `band` of so many values, with its number. `steps` is about how much arithmetic one value takes.
pub(crate) fn each_band<T: Send>(out: &mut [T], band: usize, steps: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let band = band.max(1);
    let count = out.len().div_ceil(band);
    let helpers = Helpers::take((out.len().saturating_mul(steps) / FEW).min(count));
    // Bands for each thread.
    let each = count.div_ceil(helpers.0 + 1).max(1);
    let run = |first: usize, part: &mut [T]| {
        for (n, values) in part.chunks_mut(band).enumerate() {
            work(first + n, values);
        }
    };
    std::thread::scope(|scope| {
        let mut parts = out.chunks_mut(each.saturating_mul(band)).enumerate();
        let own = parts.next();
        for (n, part) in parts {
            let run = &run;
            scope.spawn(move || run(n * each, part));
        }
        if let Some((_, part)) = own {
            run(0, part);
        }
    });
}
