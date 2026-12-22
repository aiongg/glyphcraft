//! One job per item on several threads, with the results in item order.
//!
//! [`map`] gives the same results, and the same failure (that of the first item in order), on any
//! number of threads, as long as a job depends only on its item: state a job keeps between items
//! ([`map`]'s `state`) may only be a cache. The workers are asked to stop when the calling thread is
//! ([`crate::stop`]), and a job's panic comes back as a failure. A job that itself calls [`map`]
//! runs that on its own thread.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use crate::stop;

/// Most threads one call uses, however many cores there are.
pub const MAX_THREADS: usize = 64;
/// The stack of a worker: that of a main thread, as jobs recurse as deep as they do there.
const STACK: usize = 8 << 20;
/// How often the calling thread looks whether it was asked to stop while it waits.
const POLL: Duration = Duration::from_millis(5);

/// The limit of threads that [`set_default`] gave; 0 for none.
static DEFAULT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// The limit of threads that [`with`] gave this thread; 0 for none.
    static OWN: Cell<usize> = const { Cell::new(0) };
}

/// Limits the threads of every thread's calls that [`with`] does not limit; 0 lifts the limit.
pub fn set_default(threads: usize) {
    DEFAULT.store(threads, Ordering::Relaxed);
}

/// Puts back the limit there was before.
struct Restore(usize);

impl Drop for Restore {
    fn drop(&mut self) {
        OWN.with(|own| own.set(self.0));
    }
}

/// Runs `f` with at most `threads` threads for the calls it makes on this thread; 0 leaves the
/// limit as it is.
pub fn with<T>(threads: usize, f: impl FnOnce() -> T) -> T {
    let before = OWN.with(Cell::get);
    let _restore = Restore(before);
    if threads > 0 {
        OWN.with(|own| own.set(threads));
    }
    f()
}

/// The most threads a call on this thread uses: the limit of [`with`], else of [`set_default`],
/// else every core, and never more than the cores or [`MAX_THREADS`]. One in the browser.
pub fn threads() -> usize {
    if cfg!(target_arch = "wasm32") {
        return 1;
    }
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get).min(MAX_THREADS);
    let own = OWN.with(Cell::get);
    let limit = if own > 0 { own } else { DEFAULT.load(Ordering::Relaxed) };
    if limit > 0 { limit.min(cores) } else { cores }
}

/// Why [`map`] has no results.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure<E> {
    /// The calling thread was asked to stop.
    Cancelled,
    /// The job of the item at `index` panicked.
    Panicked { index: usize, message: String },
    /// The job of an item failed.
    Failed(E),
}

/// What a job gave, or the message of its panic.
type Outcome<R, E> = Result<Result<R, E>, String>;

fn run<I, S, R, E>(job: &(impl Fn(&mut S, usize, &I) -> Result<R, E> + Sync), state: &mut S, index: usize, item: &I) -> Outcome<R, E> {
    catch_unwind(AssertUnwindSafe(|| job(state, index, item))).map_err(|payload| {
        let text = payload.downcast_ref::<&str>().map(|s| (*s).to_string());
        text.or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "unknown panic".to_string())
    })
}

fn failure<R, E>(index: usize, outcome: Outcome<R, E>) -> Result<R, Failure<E>> {
    match outcome {
        Ok(Ok(done)) => Ok(done),
        Ok(Err(e)) => Err(Failure::Failed(e)),
        Err(message) => Err(Failure::Panicked { index, message }),
    }
}

/// `job` of every item of `items`, on at most [`threads`] threads, each with a `state` of its own.
pub fn map<I: Sync, S, R: Send, E: Send>(
    items: &[I],
    state: impl Fn() -> S + Sync,
    job: impl Fn(&mut S, usize, &I) -> Result<R, E> + Sync,
) -> Result<Vec<R>, Failure<E>> {
    if stop::requested() && !items.is_empty() {
        return Err(Failure::Cancelled);
    }
    let workers = threads().min(items.len());
    if workers > 1 {
        let next = AtomicUsize::new(0);
        let failed = AtomicBool::new(false);
        let cancelled = Arc::new(AtomicBool::new(false));
        let (send, receive) = channel::<(usize, Outcome<R, E>)>();
        let mut got = Vec::with_capacity(items.len());
        let spawned = std::thread::scope(|scope| {
            let mut spawned = 0usize;
            for _ in 0..workers {
                let send = send.clone();
                let cancel = Arc::clone(&cancelled);
                let (next, failed, state, job) = (&next, &failed, &state, &job);
                let worker = move || {
                    let ask = Arc::clone(&cancel);
                    let ask: stop::Ask = Rc::new(move || ask.load(Ordering::Relaxed));
                    stop::with(Some(ask), || {
                        with(1, || {
                            let mut own = state();
                            // An index once taken is always run, so every item before a failed one
                            // has its result.
                            while !cancel.load(Ordering::Relaxed) && !failed.load(Ordering::Relaxed) {
                                let index = next.fetch_add(1, Ordering::Relaxed);
                                let Some(item) = items.get(index) else { break };
                                let outcome = run(job, &mut own, index, item);
                                if !matches!(outcome, Ok(Ok(_))) {
                                    failed.store(true, Ordering::Relaxed);
                                }
                                if send.send((index, outcome)).is_err() {
                                    break;
                                }
                            }
                        });
                    });
                };
                let builder = std::thread::Builder::new().name("glyphcraft-glyphs".into()).stack_size(STACK);
                if builder.spawn_scoped(scope, worker).is_ok() {
                    spawned += 1;
                }
            }
            drop(send);
            loop {
                match receive.recv_timeout(POLL) {
                    Ok(one) => got.push(one),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if !cancelled.load(Ordering::Relaxed) && stop::requested() {
                    cancelled.store(true, Ordering::Relaxed);
                }
            }
            spawned
        });
        // Without a single worker, the items are run here.
        if spawned > 0 {
            if cancelled.load(Ordering::Relaxed) {
                return Err(Failure::Cancelled);
            }
            got.sort_unstable_by_key(|(index, _)| *index);
            return got.into_iter().map(|(index, outcome)| failure(index, outcome)).collect();
        }
    }
    let mut own = state();
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        if stop::requested() {
            return Err(Failure::Cancelled);
        }
        out.push(failure(index, run(&job, &mut own, index, item))?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
    use super::*;

    fn run_on(threads: usize, items: &[u32], job: impl Fn(u32) -> Result<u32, u32> + Sync) -> Result<Vec<u32>, Failure<u32>> {
        with(threads, || map(items, || (), |(), _, &item| job(item)))
    }

    #[test]
    fn results_and_the_first_failure_are_those_of_the_item_order() {
        let items: Vec<u32> = (0..200).collect();
        for threads in [1, 8] {
            // Early items take longest, so they finish last.
            let slow = |i: u32| {
                std::thread::sleep(Duration::from_micros(u64::from(200 - i) * 5));
                Ok(i * 2)
            };
            assert_eq!(run_on(threads, &items, slow).unwrap(), items.iter().map(|i| i * 2).collect::<Vec<_>>());
            let two_bad = |i: u32| {
                if i == 30 {
                    std::thread::sleep(Duration::from_millis(20));
                }
                if i == 30 || i == 31 { Err(i) } else { Ok(i) }
            };
            assert_eq!(run_on(threads, &items, two_bad), Err(Failure::Failed(30)));
            let panics = |i: u32| if i == 7 { panic!("boom {i}") } else { Ok(i) };
            assert_eq!(run_on(threads, &items, panics), Err(Failure::Panicked { index: 7, message: "boom 7".into() }));
        }
    }

    #[test]
    fn a_stop_reaches_the_workers_within_one_item_each() {
        let items: Vec<u32> = (0..500).collect();
        for threads in [1, 8] {
            let ran = Arc::new(AtomicUsize::new(0));
            let seen = Arc::clone(&ran);
            let ask: stop::Ask = Rc::new(move || seen.load(Ordering::SeqCst) > 0);
            let out = stop::with(Some(ask), || {
                run_on(threads, &items, |i| {
                    ran.fetch_add(1, Ordering::SeqCst);
                    // On a worker, wait for the stop to arrive; the calling thread has it at once.
                    let mut waited = 0;
                    while !stop::requested() && waited < 2_000 {
                        std::thread::sleep(Duration::from_millis(1));
                        waited += 1;
                    }
                    Ok(i)
                })
            });
            assert_eq!(out, Err(Failure::Cancelled));
            assert!(ran.load(Ordering::SeqCst) <= threads, "{} items ran on {threads} threads", ran.load(Ordering::SeqCst));
        }
    }

    #[test]
    fn a_call_inside_a_job_stays_on_its_thread() {
        let items = [1u32, 2, 3, 4];
        let inside = with(4, || map(&items, || (), |(), _, _| Ok::<_, u32>(threads()))).unwrap();
        if inside.len() > 1 && std::thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
            assert!(inside.iter().all(|&n| n == 1), "{inside:?}");
        }
        assert_eq!(with(1, threads), 1);
        assert_eq!(with(1, || with(0, threads)), 1);
    }
}
