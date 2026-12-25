//! The repairs one pressed for in Checks. Each is made on a copy of the font beside the window ([`Running`]), and the
//! window's frame puts it in, wherever one is then ([`Repairs::poll`]).
//!
//! A repair never lands late: it stands on the revision of the font it was pressed at, and is dropped with a word when the
//! font is another one by the time it is made. The font it came from takes it also behind another one, and closing that font
//! ends it. Repairs of one font follow each other: the next stands on the font the one before it made.
//!
//! The window says what each did ([`Digest`]), also of one that landed.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use serde_json::Value;

use super::ChecksWords;
use super::digest::Digest;
use super::found::{self, Chosen, Scope, Start};
use super::plain::PlainWords;
use crate::app::GlyphCraftApp;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::release::work::{Desk, Progress, Running};

/// What the calls did, and the font after them.
type Made = Result<(Digest, Arc<Font>), String>;

/// What a repair does when the font is another one than at the press, because another repair or a drag landed before it.
#[derive(Clone)]
pub enum Anew {
    /// Its calls as they are.
    Calls,
    /// Fix looks for what it is about, and calls for what is there of it.
    One(Chosen),
    /// Fix All is tried, with these looks after each round: its calls after the first come from what was found in the other
    /// font. The same where no trial made the font.
    All(Vec<Scope>),
}

/// What a press asks for.
pub struct Pressed {
    /// The name of the step in the history.
    pub label: String,
    /// The parameters of the calls of `audit.fix`, one after the other.
    pub calls: Vec<Value>,
    pub anew: Anew,
    /// What is known before them ([`super::found::before`]).
    pub told: Digest,
    pub ready: Option<Ready>,
}

/// What a trial of the same calls made.
pub struct Ready {
    /// The revision it began from.
    pub at: u64,
    pub font: Arc<Font>,
    pub told: Digest,
}

struct Repair {
    /// The document, and the revision the repair stands on.
    doc: u64,
    at: u64,
    /// The revision at the press.
    from: u64,
    /// Something was being moved at the press, which became a step of its own right after it.
    settles: bool,
    pressed: Pressed,
    work: Option<Running<Made>>,
}

/// The repairs under way in the window, the oldest first.
#[derive(Default)]
pub struct Repairs {
    queue: Vec<Repair>,
    /// How many ended without a change.
    vain: u64,
}

impl Drop for Repair {
    fn drop(&mut self) {
        if let Some(work) = &self.work {
            work.desk.stop();
        }
    }
}

impl Repairs {
    /// Takes a repair of the font as it is now. The next pass of the frame begins it.
    pub fn press(&mut self, app: &GlyphCraftApp, pressed: Pressed) {
        let Some(doc) = app.session.active() else { return };
        self.queue.push(Repair {
            doc: doc.id,
            at: doc.revision,
            from: doc.revision,
            settles: app.session.interaction().is_some(),
            pressed,
            work: None,
        });
        if let Some(ctx) = &app.window {
            ctx.request_repaint();
        }
    }

    /// Whether a repair of the document `doc` is under way.
    pub fn busy(&self, doc: u64) -> bool {
        self.queue.iter().any(|repair| repair.doc == doc)
    }

    /// How far the repair of the document `doc` is, once it began.
    pub fn progress(&self, doc: u64) -> Option<Progress> {
        self.queue.iter().filter(|repair| repair.doc == doc).find_map(|repair| Some(repair.work.as_ref()?.desk.progress()))
    }

    /// How many repairs ended without a change so far.
    pub fn vain(&self) -> u64 {
        self.vain
    }

    /// Goes on with the repairs; what there is to say about one that ended. Called in every pass before the font is read.
    pub fn poll(&mut self, app: &mut GlyphCraftApp, ui: &Ui) -> Option<String> {
        if self.queue.is_empty() {
            return None;
        }
        let words = Env::of(ui).words::<ChecksWords>();
        if self.drop_late(app) {
            self.vain += 1;
            ui.ctx().request_repaint();
            return Some(words.moved.as_str().to_string());
        }
        // While something is being moved the font stays as it is. If that changes it, the repair is late.
        if app.session.interaction().is_some() || self.queue.is_empty() {
            return None;
        }
        let made = self.first(app)?;
        let mut repair = self.queue.remove(0);
        ui.ctx().request_repaint();
        let t = Tongue::of(ui);
        let said = |why: String| plain_text::refusal(&t, &why, None);
        let why = match made {
            Ok((told, font)) if told.changed() => match self.put(app, &mut repair, font) {
                Ok(()) => return Some(told.text(&words, &Env::of(ui).words::<PlainWords>(), &t)),
                Err(why) => said(why),
            },
            Ok((told, _)) => told.nothing(&words).to_string(),
            Err(why) => said(why),
        };
        self.vain += 1;
        Some(why)
    }

    /// Forgets the repairs whose font was closed, and those whose font has changed since. Whether there were any of these.
    fn drop_late(&mut self, app: &GlyphCraftApp) -> bool {
        let mut late = false;
        self.queue.retain_mut(|repair| {
            let Some(doc) = app.session.documents().iter().find(|doc| doc.id == repair.doc) else { return false };
            if std::mem::take(&mut repair.settles) {
                repair.at = doc.revision;
            }
            late |= doc.revision != repair.at;
            doc.revision == repair.at
        });
        late
    }

    /// What the first repair made, once it is there. Begins it before that.
    fn first(&mut self, app: &GlyphCraftApp) -> Option<Made> {
        let repair = self.queue.first_mut()?;
        if let Some(work) = &repair.work {
            // The outer refusal is a crash of the work.
            return work.take().map(|out| out.and_then(|made| made));
        }
        if let Some(ready) = repair.pressed.ready.take().filter(|ready| ready.at == repair.at) {
            return Some(Ok((ready.told, ready.font)));
        }
        let (mut calls, mut told) = (repair.pressed.calls.clone(), repair.pressed.told.clone());
        let anew = match &repair.pressed.anew {
            Anew::One(_) if repair.at == repair.from => Anew::Calls,
            anew => anew.clone(),
        };
        let job = move |session: &mut Session, desk: &Desk| -> Made {
            let font = |session: &Session| session.doc().map(|doc| Arc::clone(&doc.font)).map_err(|e| e.to_string());
            match anew {
                Anew::Calls => {}
                Anew::One(chosen) => match chosen.look(session, desk)? {
                    Some((call, before)) => (calls, told) = (vec![call], before),
                    None => return Ok((Digest::default(), font(session)?)),
                },
                Anew::All(scopes) => {
                    let tried = found::try_all(session, desk, Start { scopes, kinds: None, memory: None })?;
                    let made = tried.font.map_or_else(|| font(session), Ok)?;
                    return Ok((tried.told, made));
                }
            }
            for (i, call) in calls.iter().enumerate() {
                desk.begin(i, calls.len());
                let reply = desk.run(session, "audit.fix", call)?;
                told.add(call, &reply);
            }
            Ok((told, font(session)?))
        };
        repair.work = Running::on(app, repair.doc, "repair", job);
        None
    }

    /// Puts the font a repair made in place of the one it stands on, as one undo step. What was pressed after it stands on
    /// that font then.
    fn put(&mut self, app: &mut GlyphCraftApp, repair: &mut Repair, font: Arc<Font>) -> Result<(), String> {
        let label = std::mem::take(&mut repair.pressed.label);
        let put = app.session.edit_in(repair.doc, &label, move |f| {
            *f = Font::clone(&font);
            Ok(())
        });
        put.map_err(|e| e.to_string())?;
        app.view_changed();
        if let Some(doc) = app.session.documents().iter().find(|doc| doc.id == repair.doc) {
            self.queue.iter_mut().filter(|next| next.doc == doc.id).for_each(|next| next.at = doc.revision);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
