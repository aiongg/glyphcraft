//! Where the time of a frame goes: what makes a drag slow is found with the control request `ui.times`
//! (`docs/control-protocol.md`).
//!
//! [`time`] runs a part of the frame under a name. Parts nest: one inside another is counted in both, and is listed as
//! `outer/inner`. Nothing is measured until the request starts it.

use std::cell::RefCell;
use std::collections::VecDeque;

use serde_json::{Value, json};

/// Most frames kept, most parts told apart, and how deep they nest.
const MAX_FRAMES: usize = 600;
const MAX_PARTS: usize = 500;
const MAX_DEPTH: usize = 12;

thread_local! {
    static TIMES: RefCell<Times> = RefCell::default();
}

#[derive(Default)]
struct Times {
    on: bool,
    /// The part each one stands in, and its name.
    parts: Vec<(Option<usize>, &'static str)>,
    /// The parts that run now, the innermost last.
    open: Vec<usize>,
    /// What each part took in this frame, in milliseconds, and how often it ran: a frame that lays out the window twice
    /// runs its parts twice.
    now: Vec<(f64, u32)>,
    frames: VecDeque<Frame>,
}

struct Frame {
    parts: Vec<(f64, u32)>,
    /// What the window's thread worked on the frame, painting too; `None` where nobody says.
    whole: Option<f64>,
}

/// Seconds since some moment; `None` on the web, where nothing is measured.
pub fn clock() -> Option<f64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        Some(START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64())
    }
    #[cfg(target_arch = "wasm32")]
    None
}

/// Runs `part`, and counts its time under `name` while the times are taken.
pub fn time<R>(name: &'static str, part: impl FnOnce() -> R) -> R {
    let begun = TIMES.with_borrow_mut(|t| t.begin(name)).zip(clock());
    let out = part();
    if let Some((depth, from)) = begun
        && let Some(to) = clock()
    {
        TIMES.with_borrow_mut(|t| t.end(depth, (to - from) * 1000.0));
    }
    out
}

/// A new frame of the main window begins. `whole` is what the one before it took in all, in seconds.
pub fn frame(whole: Option<f32>) {
    TIMES.with_borrow_mut(|t| t.frame(whole.map(|s| f64::from(s) * 1000.0)));
}

/// Starts afresh, or stops; what was measured stays readable after a stop.
pub fn measure(on: bool) {
    TIMES.with_borrow_mut(|t| if on { *t = Times { on, ..Times::default() } } else { t.on = false });
}

/// The kept frames in which the part `with` ran, or all of them.
pub fn report(with: Option<&str>) -> Value {
    TIMES.with_borrow(|t| t.report(with))
}

impl Times {
    /// How deep the part stands, when it is measured.
    fn begin(&mut self, name: &'static str) -> Option<usize> {
        if !self.on || self.open.len() >= MAX_DEPTH {
            return None;
        }
        let key = (self.open.last().copied(), name);
        let part = match self.parts.iter().position(|p| *p == key) {
            Some(part) => part,
            None if self.parts.len() < MAX_PARTS => {
                self.parts.push(key);
                self.parts.len() - 1
            }
            None => return None,
        };
        self.open.push(part);
        Some(self.open.len() - 1)
    }

    fn end(&mut self, depth: usize, took: f64) {
        let Some(part) = self.open.get(depth).copied() else { return };
        self.open.truncate(depth);
        if self.now.len() <= part {
            self.now.resize(part + 1, (0.0, 0));
        }
        if let Some((sum, runs)) = self.now.get_mut(part) {
            *sum += took;
            *runs += 1;
        }
    }

    fn frame(&mut self, whole: Option<f64>) {
        // A command that failed badly left its part open.
        self.open.clear();
        let parts = std::mem::take(&mut self.now);
        if !self.on || parts.is_empty() {
            return;
        }
        self.frames.push_back(Frame { parts, whole });
        if self.frames.len() > MAX_FRAMES {
            self.frames.pop_front();
        }
    }

    fn path(&self, part: usize) -> String {
        let mut names = Vec::new();
        let mut at = Some(part);
        while let Some((outer, name)) = at.and_then(|i| self.parts.get(i)) {
            names.push(*name);
            at = *outer;
        }
        names.reverse();
        names.join("/")
    }

    fn report(&self, with: Option<&str>) -> Value {
        let paths: Vec<String> = (0..self.parts.len()).map(|i| self.path(i)).collect();
        let of = |frame: &Frame, part: usize| frame.parts.get(part).copied().unwrap_or_default();
        let ran = |frame: &&Frame| with.is_none_or(|with| paths.iter().position(|p| p == with).is_some_and(|i| of(frame, i).1 > 0));
        let frames: Vec<&Frame> = self.frames.iter().filter(ran).collect();
        let outermost = |frame: &Frame| -> f64 {
            let tops = self.parts.iter().enumerate().filter(|(_, (outer, _))| outer.is_none());
            tops.map(|(i, _)| of(frame, i).0).sum()
        };
        let whole: Vec<f64> = frames.iter().filter_map(|f| f.whole).collect();
        let rest: Vec<f64> = frames.iter().filter_map(|f| Some((f.whole? - outermost(f)).max(0.0))).collect();
        let parts = paths.iter().enumerate().map(|(i, path)| {
            let mut row = spread(frames.iter().map(|f| of(f, i).0).collect());
            if let Some(row) = row.as_object_mut() {
                let mut runs: Vec<u32> = frames.iter().map(|f| of(f, i).1).collect();
                runs.sort_unstable();
                row.insert("runs".into(), json!(runs.get(runs.len() / 2)));
                row.insert("part".into(), json!(path));
            }
            row
        });
        json!({ "measuring": self.on, "frames": frames.len(), "whole": spread(whole), "rest": spread(rest), "parts": parts.collect::<Vec<_>>() })
    }
}

/// The middle one, the 95th of 100 and the longest of some times.
fn spread(mut times: Vec<f64>) -> Value {
    times.sort_by(f64::total_cmp);
    let at =
        |part: f64| times.get(((times.len() as f64 * part) as usize).min(times.len().saturating_sub(1))).map(|ms| (ms * 1000.0).round() / 1000.0);
    json!({ "medianMs": at(0.5), "p95Ms": at(0.95), "maxMs": at(1.0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_counts_in_the_one_around_it_and_frames_without_the_asked_part_are_left_out() {
        measure(true);
        time("window", || time("canvas", || ()));
        frame(None);
        for ms in [3.0, 5.0] {
            TIMES.with_borrow_mut(|t| {
                let window = t.begin("window").unwrap();
                let command = t.begin("command").unwrap();
                t.end(command, ms);
                t.end(window, ms + 1.0);
            });
            frame(Some(0.010));
        }
        let all = report(None);
        assert_eq!(all["frames"], 3);
        let drag = report(Some("window/command"));
        assert_eq!((&drag["frames"], &drag["whole"]["medianMs"], &drag["rest"]["maxMs"]), (&json!(2), &json!(10.0), &json!(6.0)));
        let part = |name: &str| drag["parts"].as_array().unwrap().iter().find(|p| p["part"] == name).unwrap()["maxMs"].clone();
        assert_eq!((part("window"), part("window/command"), part("window/canvas")), (json!(6.0), json!(5.0), json!(0.0)));
        assert_eq!(drag["parts"][0]["runs"], 1);
        measure(false);
        time("window", || ());
        frame(None);
        assert_eq!(report(None)["frames"], 3, "nothing is measured after the stop");
    }
}
