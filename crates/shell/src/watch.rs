//! Notices that another program changed the files of an open font. The dates and sizes of the files are looked at when the app
//! gets the keys and every [`EVERY`] seconds while it has them, on a thread of its own: a font can be thousands of files on a
//! drive that is slow or gone. What a look saw counts only while the font stands as it did when the look began, so that a save
//! here in between drops it. Every state of the files is told once.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::cmd::external_changes::{DiskLook, DiskState, Seen, looks};

/// How often the files are looked at, in seconds.
pub const EVERY: f64 = 4.0;
/// How many times the length of a look passes before the next one.
const REST: f64 = 10.0;
/// Most looks under way: one at a drive that does not answer stays until it does.
const MAX_LOOKS: usize = 16;
/// How long files that changed must stand still.
const SETTLE: Duration = Duration::from_millis(300);

/// Where a look leaves what it saw, with the seconds it took.
type Landing = Arc<Mutex<Option<(Seen, f64)>>>;

#[derive(Default)]
pub struct Watch {
    focused: bool,
    /// The font of each look under way, and its result to come.
    under_way: Vec<(u64, Landing)>,
    /// When each font may be looked at again.
    next: BTreeMap<u64, f64>,
    /// The state of each font's files that was told last.
    told: Vec<DiskState>,
    /// The fonts whose change nobody has answered yet, the first one first.
    changed: Vec<u64>,
    /// Fonts a save here failed for: what it left on disk is not another program's.
    ours: BTreeSet<u64>,
}

impl Watch {
    /// The next font to ask about.
    pub fn changed(&self) -> Option<u64> {
        self.changed.first().copied()
    }

    pub fn answered(&mut self, font: u64) {
        self.changed.retain(|changed| *changed != font);
    }

    pub fn save_failed(&mut self, font: u64) {
        self.ours.insert(font);
    }

    /// Takes what the looks saw and starts those that are due; none at the fonts in `saving`.
    pub fn tick(&mut self, session: &Session, ctx: &egui::Context, now: f64, focused: bool, saving: &[u64]) {
        let gained = focused && !self.focused;
        self.focused = focused;
        self.land(session, now, saving);
        if !focused {
            return;
        }
        for (look, landing) in self.due(session, now, gained) {
            if saving.contains(&look.doc) {
                self.under_way.retain(|(font, _)| *font != look.doc);
                continue;
            }
            let ctx = ctx.clone();
            let job = move || {
                let began = Instant::now();
                let seen = look.look(SETTLE);
                if let Ok(mut landing) = landing.lock() {
                    *landing = Some((seen, began.elapsed().as_secs_f64()));
                }
                drop(landing);
                ctx.request_repaint();
            };
            if let Err(e) = std::thread::Builder::new().name("glyphcraft.watch".to_owned()).spawn(job) {
                log::warn!("the files of a font are not watched: {e}");
            }
        }
    }

    fn land(&mut self, session: &Session, now: f64, saving: &[u64]) {
        let mut ended = Vec::new();
        self.under_way.retain(|(font, landing)| {
            // Read before the result: a thread that is gone leaves nothing any more.
            let gone = Arc::strong_count(landing) == 1;
            let result = landing.lock().ok().and_then(|mut landing| landing.take());
            if result.is_none() && !gone {
                return true;
            }
            let (seen, took) = result.unwrap_or((Seen::Unknown, 0.0));
            ended.push((*font, seen, took));
            false
        });
        for (font, seen, took) in ended {
            self.next.insert(font, now + EVERY.max(took * REST));
            match seen {
                // What a save here writes at the moment is not another program's.
                _ if saving.contains(&font) => {}
                Seen::Unknown => {}
                Seen::Same => {
                    self.ours.remove(&font);
                    self.answered(font);
                    self.told.retain(|told| told.doc != font);
                }
                Seen::Changed(state) => {
                    let ours = self.ours.remove(&font);
                    if !state.applies(session) || self.told.iter().any(|told| told.same_state(&state)) {
                        continue;
                    }
                    self.told.retain(|told| told.doc != font);
                    self.told.push(state);
                    // What changed the font's files may have changed those beside it.
                    session.look_again();
                    if !ours && !self.changed.contains(&font) {
                        self.changed.push(font);
                    }
                }
            }
        }
        self.told.retain(|state| state.applies(session));
        self.changed.retain(|font| self.told.iter().any(|told| told.doc == *font));
        let open = |font: u64| session.documents().iter().any(|doc| doc.id == font);
        self.next.retain(|font, _| open(*font));
        self.ours.retain(|font| open(*font));
    }

    /// The looks to start now; `gained`: the app just got the keys.
    fn due(&mut self, session: &Session, now: f64, gained: bool) -> Vec<(DiskLook, Landing)> {
        let ready = |watch: &Watch, font: u64| {
            let rests = !gained && watch.next.get(&font).is_some_and(|at| *at > now);
            !rests && watch.under_way.len() < MAX_LOOKS && watch.under_way.iter().all(|(at, _)| *at != font)
        };
        // Asked in every frame: what to look at is worked out only when it is time for it.
        if !session.documents().iter().any(|doc| doc.stamp.is_some() && ready(self, doc.id)) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for look in looks(session) {
            if !ready(self, look.doc) {
                continue;
            }
            let landing = Landing::default();
            self.under_way.push((look.doc, Arc::clone(&landing)));
            out.push((look, landing));
        }
        out
    }
}
