//! Work on a copy of the font that takes longer than a frame, on a thread of its own: the window goes on meanwhile.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use egui::ViewportId;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Ui};

/// The font, the state of it and what was wanted.
type Key = (u64, u64, String);
type Worked<T> = Result<T, String>;

/// How long until the window that waits looks again, should the word that the work has ended not reach it.
const LOOK: Duration = Duration::from_millis(100);

struct Slot<T> {
    running: Option<(Key, Receiver<Worked<T>>)>,
    done: Option<(Key, Rc<Worked<T>>)>,
}

/// One such piece of work, with its last result.
pub struct Beside<T>(Rc<RefCell<Slot<T>>>);

impl<T> Default for Beside<T> {
    fn default() -> Beside<T> {
        Beside(Rc::new(RefCell::new(Slot { running: None, done: None })))
    }
}

impl<T: Send + 'static> Beside<T> {
    /// Works it out again the next time, for a result that depends on more than the font: on the files of a folder.
    pub fn forget(&self) {
        self.0.borrow_mut().done = None;
    }

    /// The last result for this font, which can be older than the font is now.
    pub fn last(&self, cx: &Cx<'_>) -> Option<Rc<Worked<T>>> {
        let font = cx.doc()?.id;
        self.0.borrow().done.as_ref().filter(|(key, _)| key.0 == font).map(|(_, result)| Rc::clone(result))
    }

    /// What `work` made of the font as it is now; `None` while it is still being worked out. `about` says
    /// what else the result depends on. `work` gets a session of its own with this font alone; what it changes there is
    /// lost. Two never run at once: when the font changes meanwhile, the next begins when the running one has ended.
    pub fn get(&self, ui: &Ui, cx: &Cx<'_>, about: &str, work: impl FnOnce(&mut Session) -> Worked<T> + Send + 'static) -> Option<Rc<Worked<T>>> {
        let doc = cx.doc()?;
        self.at(ui, cx, (doc.id, doc.revision, about.to_owned()), work)
    }

    /// [`Beside::get`] for a result that goes by `about` alone: another change of the font doesn't have it worked out again.
    pub fn by(&self, ui: &Ui, cx: &Cx<'_>, about: &str, work: impl FnOnce(&mut Session) -> Worked<T> + Send + 'static) -> Option<Rc<Worked<T>>> {
        self.at(ui, cx, (cx.doc()?.id, 0, about.to_owned()), work)
    }

    fn at(&self, ui: &Ui, cx: &Cx<'_>, now: Key, work: impl FnOnce(&mut Session) -> Worked<T> + Send + 'static) -> Option<Rc<Worked<T>>> {
        let mut slot = self.0.borrow_mut();
        let ended = slot.running.as_ref().and_then(|(_, result)| match result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("This could not be worked out.".to_owned())),
        });
        if let Some(result) = ended {
            slot.done = slot.running.take().map(|(key, _)| (key, Rc::new(result)));
        }
        if slot.running.is_none() && slot.done.as_ref().is_none_or(|(key, _)| *key != now) {
            let (send, receive) = channel();
            slot.running = Some((now.clone(), receive));
            // A dialog has a window of its own, which is drawn anew only when it is asked for.
            let (font, ctx, asking) = (now.0, ui.ctx().clone(), ui.ctx().viewport_id());
            cx.work(move |session, _, _| {
                let away = session.detached_from(font);
                let begun = away.map_err(|e| e.to_string()).and_then(|away| {
                    // The browser has no threads: there the window waits.
                    if cfg!(target_arch = "wasm32") {
                        let _ = send.send(work(&mut Session::from(away.session())));
                        ctx.request_repaint_of(asking);
                        return Ok(());
                    }
                    let send = send.clone();
                    let ctx = ctx.clone();
                    let begun = std::thread::Builder::new().name("beside the window".to_owned()).spawn(move || {
                        // The window may be closed by now: with the root every window that is left is drawn.
                        let _ = send.send(work(&mut Session::from(away.session())));
                        ctx.request_repaint_of(asking);
                        ctx.request_repaint_of(ViewportId::ROOT);
                    });
                    begun.map(|_| ()).map_err(|e| e.to_string())
                });
                if let Err(e) = begun {
                    let _ = send.send(Err(e));
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                None
            });
        }
        if slot.running.is_some() {
            ui.ctx().request_repaint_after(LOOK);
        }
        slot.done.as_ref().filter(|(key, _)| *key == now).map(|(_, result)| Rc::clone(result))
    }
}
