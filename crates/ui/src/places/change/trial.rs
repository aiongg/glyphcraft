//! The run that shows what the button will do. It is the run of the button itself, on a copy of the font: what it made is
//! what goes into the font when the button is pressed while nothing changed since ([`Trial::take`]).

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
    /// What the run before made stays until the next one ended.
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
    /// run under way ends before the next one begins, so that one sees something on the way.
    pub fn go_on(&mut self, wanted: Option<&Wanted>, cx: &mut PlaceCx<'_>) {
        if let Some(work) = self.work.take() {
            match work.running.take() {
                None => self.work = Some(work),
                Some(made) => {
                    let out = made.unwrap_or_else(Err);
                    if let Ok(out) = &out {
                        self.show(&out.font, cx);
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
        if self.came.as_ref().is_some_and(|(work, _)| wanted.is_of(&font, work)) {
            return;
        }
        match &self.work {
            // Of a font that is no longer there nothing is worth seeing.
            Some(work) if !Arc::ptr_eq(&work.base, &font) => work.running.desk.stop(),
            Some(_) => {}
            None => self.work = begin(wanted, 0, cx),
        }
    }

    fn show(&mut self, font: &Arc<Font>, cx: &mut PlaceCx<'_>) {
        let id = cx.view.doc.id;
        let Ok(away) = cx.old_window().session.detached_from(id) else { return };
        let mut session = away.with_font(Arc::clone(font)).session();
        let doc = Doc::read(&mut session, self.copy.as_ref().map(|copy| &copy.doc));
        self.copy = doc.map(|doc| Copy { session, doc });
    }

    /// The run for exactly `wanted`, ended or under way.
    pub fn take(&mut self, wanted: &Wanted, font: &Arc<Font>) -> Option<Work> {
        if let Some((work, out)) = self.came.take_if(|(work, out)| out.is_ok() && wanted.is_of(font, work)) {
            return Some(Work { running: Running::over(out), ..work });
        }
        self.work.take_if(|work| wanted.is_of(font, work))
    }

    /// The font as the steps leave it. Its row of weights starts where the font does: read it at a weight one names
    /// ([`View::shown_at`], [`View::kern_at`]).
    pub fn view(&self) -> Option<View> {
        let copy = self.copy.as_ref()?;
        Some(View { doc: Rc::clone(&copy.doc), weight: copy.doc.start, store: Rc::clone(&self.store) })
    }

    /// Why there is no copy: the refusal of the last run.
    pub fn refusal(&self) -> Option<&str> {
        self.came.as_ref().and_then(|(_, out)| out.as_ref().err()).map(String::as_str).filter(|why| !why.is_empty())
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
