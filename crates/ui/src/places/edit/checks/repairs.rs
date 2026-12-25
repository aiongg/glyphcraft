//! The repairs one pressed for in Checks. Each is made on a copy of the font beside the window ([`Running`]), and the
//! window's frame puts it in, wherever one is then ([`Repairs::poll`]).
//!
//! A repair never lands late: it stands on the revision of the font it was pressed at, and is dropped with a word when the
//! font is another one by the time it is made. The font it came from takes it also behind another one, and closing that font
//! ends it. Repairs of one font follow each other: the next stands on the font the one before it made.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use serde_json::Value;

use super::ChecksWords;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, notices};
use crate::places::release::work::{Desk, Progress, Running};

/// The replies to the calls, and the font after them.
type Made = Result<(Vec<Value>, Arc<Font>), String>;

/// What a press asks for.
pub struct Pressed {
    /// The name of the step in the history.
    pub label: String,
    /// The parameters of the calls of `audit.fix`, one after the other.
    pub calls: Vec<Value>,
    /// The font after them where a trial made it, and the revision that one began from.
    pub ready: Option<(u64, Arc<Font>)>,
}

struct Repair {
    /// The document, and the revision the repair stands on.
    doc: u64,
    at: u64,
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
        self.queue.push(Repair { doc: doc.id, at: doc.revision, settles: app.session.interaction().is_some(), pressed, work: None });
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
        let said = |why: String| notices::why(&t, None, &why);
        let why = match made {
            Ok((replies, font)) => match nothing_done(&replies.iter().collect::<Vec<&Value>>(), &words) {
                None => self.put(app, &mut repair, font).err().map(said),
                why => why,
            },
            Err(why) => Some(said(why)),
        };
        self.vain += u64::from(why.is_some());
        why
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
        if let Some((_, font)) = repair.pressed.ready.take().filter(|(at, _)| *at == repair.at) {
            return Some(Ok((Vec::new(), font)));
        }
        let calls = repair.pressed.calls.clone();
        let job = move |session: &mut Session, desk: &Desk| -> Made {
            let mut replies = Vec::new();
            for (i, call) in calls.iter().enumerate() {
                desk.begin(i, calls.len());
                replies.push(desk.run(session, "audit.fix", call)?);
            }
            let made = Arc::clone(&session.doc().map_err(|e| e.to_string())?.font);
            Ok((replies, made))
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

/// Why `replies` of `audit.fix` changed nothing. `None` when one of them did, and without replies.
pub fn nothing_done(replies: &[&Value], words: &ChecksWords) -> Option<String> {
    if replies.is_empty() || replies.iter().any(|reply| entries(reply, "applied").next().is_some()) {
        return None;
    }
    let harm = replies.iter().flat_map(|reply| entries(reply, "skipped")).find_map(|entry| entry.get("takenBack")?.as_str());
    let why = match harm {
        Some("faults") => words.more_faults.as_str(),
        Some("shape") => words.other_shape.as_str(),
        Some("blending") => words.no_blend.as_str(),
        _ => words.nothing_fixed.as_str(),
    };
    Some(why.to_string())
}

/// The entries of the list `key` of a reply.
fn entries<'v>(reply: &'v Value, key: &str) -> impl Iterator<Item = &'v Value> {
    reply.get(key).and_then(Value::as_array).into_iter().flatten()
}

#[cfg(test)]
mod tests;
