//! Lines of text for the places, without waiting for a font to be built.
//!
//! A line is shaped from a kept build of the whole font, brought up to date glyph by glyph
//! (`glyphcraft_engine::live_lines`). When none of the kept builds follows the font, at first and after an edit such as
//! a new glyph, [`lines`] starts one on the host's jobs (a thread of its own on the desktop; at once on the web) and
//! answers [`LinesNow::Building`]; the window runs another pass when it is done. One build runs at a time.
//!
//! An edit during a build brings nothing old back: the session asks the finished build whether it follows the font as
//! it is then. If so the lines are made from it for that font, else the next build starts.

use std::sync::{Arc, Mutex};

use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{Lines, LinesAsk, lines_now};
use glyphcraft_engine::live_lines::{Built, Wanted, keep_built};

use crate::app::GlyphCraftApp;
use crate::control::OWN;

/// Most builds one call makes where jobs run at once: of the first master, of the place, and of the font as it is,
/// and the last two once more where the letters of a master have other forms.
const MAX_AT_ONCE: usize = 6;

/// Lines asked for in a pass.
#[derive(Clone, Debug, PartialEq)]
pub enum LinesNow {
    /// As the font has them now, but for [`Lines::passing`].
    Ready(Lines),
    /// A font is being built for them. The place draws its plain letters, keeps nothing it made of this answer, and
    /// asks again in the next pass.
    Building,
}

/// A document, its revision and the files its feature code includes.
type State = (u64, u64, u64);

fn state(app: &GlyphCraftApp) -> Option<State> {
    app.session.active().map(|d| (d.id, d.revision, app.session.includes_seen(d).key))
}

/// Where a job leaves its result.
type Landing = Arc<Mutex<Option<Built>>>;

/// The build under way.
struct Job {
    /// The document, its revision and included files, and the place that wait for it.
    of: (State, Place),
    landing: Landing,
}

/// The build under way, if any.
#[derive(Default)]
pub struct LineWork {
    job: Option<Job>,
    /// Builds run at once: for tests that look at the first pass.
    #[cfg(test)]
    pub at_once: bool,
}

/// The lines of `ask` in the active document.
pub fn lines(app: &mut GlyphCraftApp, ask: &LinesAsk) -> Result<LinesNow, String> {
    for _ in 0..MAX_AT_ONCE {
        land(app);
        // The session need not look again while the build it asked for runs.
        let waits = app.line_work.job.as_ref().is_some_and(|job| state(app) == Some(job.of.0) && ask.place == job.of.1);
        if waits {
            break;
        }
        let wanted = match lines_now(&mut app.session, ask).map_err(|e| e.to_string())? {
            Ok(lines) => return Ok(LinesNow::Ready(lines)),
            Err(wanted) => wanted,
        };
        if app.line_work.job.is_some() {
            break;
        }
        start(app, ask.place.clone(), wanted);
    }
    Ok(LinesNow::Building)
}

/// Gives a finished build to the session.
fn land(app: &mut GlyphCraftApp) {
    let Some(job) = &app.line_work.job else { return };
    // A job the host could not start is gone without a result. Asked first: a job ends after it left one.
    let gone = Arc::strong_count(&job.landing) == 1;
    let built = job.landing.lock().ok().and_then(|mut landing| landing.take());
    if built.is_none() && !gone {
        return;
    }
    app.line_work.job = None;
    if let Some(built) = built {
        keep_built(&mut app.session, built);
    }
}

fn start(app: &mut GlyphCraftApp, place: Place, wanted: Box<Wanted>) {
    let Some(state) = state(app) else { return };
    let landing = Landing::default();
    let out = Arc::clone(&landing);
    let wake = app.window.clone();
    let job = move || {
        let built = match glyphcraft_engine::guard::catch_panic(|| wanted.run()) {
            Ok(Ok(built)) => built,
            Ok(Err(e)) => wanted.failed(e.to_string()),
            Err(why) => wanted.failed(format!("the build stopped: {why}")),
        };
        if let Ok(mut slot) = out.lock() {
            *slot = Some(built);
        }
        drop(out);
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    };
    app.line_work.job = Some(Job { of: (state, place), landing });
    #[cfg(test)]
    if app.line_work.at_once {
        OWN.run(job);
        return;
    }
    OWN.run(|| crate::jobs::spawn(&app.host, "font for lines of text", job));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

    use craft::host::{Host, ManualJobs};
    use glyphcraft_engine::Session;
    use glyphcraft_engine::cmd::text_preview_lines::{LineText, lines as at_last};
    use glyphcraft_engine::live_lines::builds;
    use serde_json::json;

    use super::*;
    use crate::app::APP;

    fn ask(app: &GlyphCraftApp) -> LinesAsk {
        let master = app.session.font().unwrap().masters[0].id.clone();
        LinesAsk::new(vec![LineText::Glyphs(vec!["a".into(), "b".into()])], Place::Master(master))
    }

    fn run(app: &mut GlyphCraftApp, id: &str, params: serde_json::Value) {
        app.session.execute(id, &params).unwrap();
    }

    /// The first pass does not build; an edit while the build runs shows in the lines made from it, and one the build
    /// cannot follow starts the next.
    #[test]
    fn a_window_does_not_wait_for_a_build_and_an_edit_meanwhile_counts() {
        let jobs = Arc::new(ManualJobs::new());
        let host = Host::builder(APP).jobs(jobs.clone()).build();
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(host));
        jobs.run_all();
        let ask = ask(&app);
        assert_eq!(lines(&mut app, &ask).unwrap(), LinesNow::Building);
        assert_eq!(lines(&mut app, &ask).unwrap(), LinesNow::Building);
        assert_eq!((jobs.waiting(), builds(&app.session)), (1, 0), "one build, not made by the window");

        run(&mut app, "spacing.setWidth", json!({"glyphs": ["a"], "value": 987}));
        assert_eq!(lines(&mut app, &ask).unwrap(), LinesNow::Building);
        jobs.run_all();
        let LinesNow::Ready(ready) = lines(&mut app, &ask).unwrap() else { panic!("the build is there") };
        assert!(ready.shaped, "{:?}", ready.message);
        assert_eq!(ready.lines[0].glyphs[0].advance, 987.0);
        assert_eq!((jobs.waiting(), builds(&app.session)), (0, 1), "the edited width takes no second build");

        run(&mut app, "glyph.newGlyph", json!({"name": "zz"}));
        assert_eq!(lines(&mut app, &ask).unwrap(), LinesNow::Building);
        run(&mut app, "glyph.newGlyph", json!({"name": "zzz"}));
        jobs.run_all();
        assert_eq!(lines(&mut app, &ask).unwrap(), LinesNow::Building, "the finished build lacks a glyph");
        jobs.run_all();
        let LinesNow::Ready(ready) = lines(&mut app, &ask).unwrap() else { panic!("the next build is there") };
        assert_eq!(ready, at_last(&mut app.session, &ask).unwrap());
    }
}
