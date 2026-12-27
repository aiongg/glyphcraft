//! The run that shows what the button will do. It is the run of the button itself, on a copy of the font: what it made is
//! what goes into the font when the button is pressed while nothing changed since ([`Trial::take`]).
//!
//! The first run leaves out the checks that take long, so that one sees something while a number is dragged. The nodes alone tell
//! then whether masters still pair up, so some are shown as left alone that will change. When it left out a check or was refused,
//! and nothing changed since, a run with all of them follows, and what that made takes its place.

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::Font;

use super::run::Order;
use super::skipped::Skipped;
use super::{Outcome, Pair, Work, begin};
use crate::places::PlaceCx;
use crate::places::release::work::Running;
use crate::places::shared::doc::Doc;
use crate::places::shared::store::{Store, View};

/// What the button would do now.
pub(super) struct Wanted {
    pub pairs: Rc<Vec<Pair>>,
    /// The glyphs nothing comes of.
    pub skipped: Rc<Vec<Skipped>>,
    pub order: Rc<Order>,
    pub label: String,
}

impl Wanted {
    fn is_of(&self, font: &Arc<Font>, work: &Work) -> bool {
        Arc::ptr_eq(font, &work.base) && Rc::ptr_eq(&self.pairs, &work.pairs) && self.order == work.order
    }
}

/// The copy a run ended with, as a place reads a font.
struct Copy {
    session: Session,
    doc: Rc<Doc>,
}

/// The run for what the button would do now, and what the last one made.
#[derive(Default)]
pub(super) struct Trial {
    work: Option<Work>,
    /// A run that ended, and what came of it.
    came: Option<(Work, Result<Outcome, String>)>,
    /// What the run before made stays until the next one ended. There is none after one that was refused.
    copy: Option<Copy>,
    /// The letters of the copies. One that is the same in the next copy is not drawn again.
    store: Rc<Store>,
}

impl Trial {
    /// Stops what runs and forgets what came.
    pub fn end(&mut self) {
        if let Some(work) = self.work.take() {
            work.running.desk.stop();
        }
        (self.came, self.copy) = (None, None);
        self.store = Rc::default();
    }

    /// Brings the copy in line with `wanted`; without it nothing would change and there is none. While one drags a number, the
    /// run under way ends before the next one begins, so that one sees something on the way. A run with all checks is stopped:
    /// there is something to see already.
    pub fn go_on(&mut self, wanted: Option<&Wanted>, cx: &mut PlaceCx<'_>) {
        if let Some(work) = self.work.take() {
            match work.running.take() {
                None => self.work = Some(work),
                // One that was stopped says nothing of its question, which may be asked again.
                Some(_) if work.running.desk.stopped() => {}
                Some(made) => {
                    let out = made.unwrap_or_else(Err);
                    match &out {
                        Ok(out) => self.show(&out.font, cx),
                        Err(_) => self.copy = None,
                    }
                    self.came = Some((work, out));
                }
            }
        }
        let Some(wanted) = wanted else {
            self.end();
            return;
        };
        let font = Arc::clone(&cx.view.doc.font);
        let came = self.came.as_ref().filter(|(work, _)| wanted.is_of(&font, work)).map(|(work, out)| work.is_final(out));
        if came == Some(true) {
            return;
        }
        let quick = came.is_none();
        match &self.work {
            // Of a font that is no longer there nothing is worth seeing.
            Some(work) if !Arc::ptr_eq(&work.base, &font) => work.running.desk.stop(),
            Some(work) if !work.quick && !wanted.is_of(&font, work) => work.running.desk.stop(),
            Some(_) => {}
            None => self.work = begin(wanted, 0, quick, cx),
        }
    }

    fn show(&mut self, font: &Arc<Font>, cx: &mut PlaceCx<'_>) {
        let id = cx.view.doc.id;
        let Ok(away) = cx.old_window().session.detached_from(id) else { return };
        let mut session = glyphcraft_engine::Session::from(away.with_font(Arc::clone(font)).session());
        let doc = Doc::read(&mut session, self.copy.as_ref().map(|copy| &copy.doc));
        self.copy = doc.map(|doc| Copy { session, doc });
    }

    /// The run for exactly `wanted`, under way, or ended with nothing left out. One under way may still turn out to have left out
    /// checks ([`Outcome::unchecked`]).
    pub fn take(&mut self, wanted: &Wanted, font: &Arc<Font>) -> Option<Work> {
        if let Some((work, out)) = self.came.take_if(|(work, out)| out.is_ok() && work.is_final(out) && wanted.is_of(font, work)) {
            return Some(Work { running: Running::over(out), ..work });
        }
        self.work.take_if(|work| !work.running.desk.stopped() && wanted.is_of(font, work))
    }

    /// The font as the steps leave it. Its row of weights starts where the font does: read it at a weight one names
    /// ([`View::shown_at`], [`View::kern_at`]).
    pub fn view(&self) -> Option<View> {
        let copy = self.copy.as_ref()?;
        Some(View { doc: Rc::clone(&copy.doc), weight: copy.doc.start, store: Rc::clone(&self.store) })
    }

    /// Why there is no copy: the refusal of the last run.
    pub fn refusal(&self) -> Option<&str> {
        self.came.as_ref().and_then(|(_, out)| out.as_ref().err()).map(String::as_str)
    }

    /// The glyphs the last run left as they are, and why.
    pub fn left(&self) -> &[Skipped] {
        self.came.as_ref().and_then(|(_, out)| out.as_ref().ok()).map(|out| out.skipped.as_slice()).unwrap_or_default()
    }

    /// Makes the letters between two masters that were asked for. `true` when the pass is worth running again.
    pub fn fulfil(&mut self) -> bool {
        self.copy.as_mut().is_some_and(|copy| self.store.fulfil(&mut copy.session))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::HashSet;

    use super::super::recipe::Recipe;
    use super::super::steps::{Kind, Step};
    use super::*;
    use crate::places::testing::started;

    /// The font may come back to what it was while a run for it is stopped: the run is made again and not taken for an answer.
    /// After a refusal there is nothing to show.
    #[test]
    fn a_stopped_run_is_no_answer_and_a_refused_one_leaves_no_copy() {
        let mut t = started();
        let mut places = t.app.places.take().unwrap();
        let ran = places.with(&mut t.app, false, |_, cx| {
            let font = Arc::clone(&cx.view.doc.font);
            let pair = Pair { from: "n".into(), to: "n".into() };
            let recipe = Recipe { steps: vec![Step::new(Kind::Sides, 5.0)], ..Recipe::default() };
            let masters = font.masters.iter().map(|m| m.id.clone()).collect();
            let order = Rc::new(Order { recipe, masters, sample: Vec::new(), takes: Arc::default() });
            let wanted = Wanted { pairs: Rc::new(vec![pair]), skipped: Rc::default(), order, label: String::new() };
            let held = |trial: &mut Trial, quick: bool| {
                let (running, land) = Running::held();
                let (pairs, skipped, order) = (Rc::clone(&wanted.pairs), Rc::clone(&wanted.skipped), Rc::clone(&wanted.order));
                trial.work = Some(Work { running, base: Arc::clone(&font), pairs, skipped, order, label: String::new(), tries: 0, quick });
                land
            };

            let mut trial = Trial::default();
            let land = held(&mut trial, true);
            trial.work.as_ref().unwrap().running.desk.stop();
            assert!(trial.take(&wanted, &font).is_none(), "the button takes no stopped run");
            land(Err(String::new()));
            trial.go_on(Some(&wanted), cx);
            assert!(trial.came.is_none() && trial.work.as_ref().is_some_and(|work| !work.running.desk.stopped()));

            trial.end();
            trial.show(&font, cx);
            assert!(trial.view().is_some());
            held(&mut trial, false)(Err("no".into()));
            trial.go_on(Some(&wanted), cx);
            assert!(trial.view().is_none() && trial.refusal() == Some("no") && trial.work.is_none());

            // One that left out checks is shown and not kept; the one with all of them follows, until something else is wanted.
            let out =
                |unchecked| Outcome { ran: Vec::new(), font: Arc::clone(&font), wrong: HashSet::new(), changed: 1, skipped: Vec::new(), unchecked };
            let mut trial = Trial::default();
            held(&mut trial, true)(Ok(out(true)));
            trial.go_on(Some(&wanted), cx);
            assert!(trial.view().is_some() && trial.work.as_ref().is_some_and(|work| !work.quick));
            assert!(trial.take(&wanted, &font).is_some_and(|work| !work.quick), "the button takes the run with all checks");
            assert!(trial.take(&wanted, &font).is_none(), "and never the one without");
            held(&mut trial, true)(Err("no".into()));
            trial.go_on(Some(&wanted), cx);
            assert!(trial.work.as_ref().is_some_and(|work| !work.quick), "a refusal may be gone with the checks");
            let _full = held(&mut trial, false);
            let recipe = Recipe { steps: vec![Step::new(Kind::Sides, 6.0)], ..Recipe::default() };
            let order = Rc::new(Order { recipe, ..(*wanted.order).clone() });
            let other = Wanted { pairs: Rc::clone(&wanted.pairs), skipped: Rc::default(), order, label: String::new() };
            trial.go_on(Some(&wanted), cx);
            assert!(!trial.work.as_ref().unwrap().running.desk.stopped());
            trial.go_on(Some(&other), cx);
            assert!(trial.work.as_ref().unwrap().running.desk.stopped());
            let mut trial = Trial::default();
            held(&mut trial, true)(Ok(out(false)));
            trial.go_on(Some(&wanted), cx);
            assert!(trial.work.is_none() && trial.take(&wanted, &font).is_some());
        });
        assert!(ran.is_some());
    }
}
