//! Notices that another program changed the files of an open document (`io.watchSourceOnDisk`), and says so in a quiet
//! line: Review…, Take In, or a cross that leaves it at that.
//!
//! The dates and sizes of the files are looked at when the window gets the focus and every [`EVERY`] seconds while it has
//! it. A look runs on a thread of its own (`glyphcraft_engine::cmd::external_changes::DiskLook`), because a font can be
//! thousands of files on a drive that is slow or gone: one at a time for a document, at most [`MAX_LOOKS`] in all, and
//! the next one waits [`REST`] times as long as the last one took. What a look saw counts only while the document stands
//! as it did when the look began, so a save here, a review or a close in between drops it.
//!
//! Every state of the files is told once. Nothing is read or changed before the person answers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Id, Rect, Ui, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::external_changes::{DiskLook, DiskState, Seen, looks};
use serde_json::json;

use super::external_changes::COMMAND;
use crate::app::{GlyphCraftApp, Msg};
use crate::places::kit::{self, Icon, icon};
use crate::places::tokens::{Look, font, gap, size};

/// How often the files are looked at while the window has the focus, in seconds.
const EVERY: f64 = 4.0;
/// How many times the length of a look passes before the next one.
const REST: f64 = 10.0;
/// Most looks under way: one at a drive that does not answer stays until it does.
const MAX_LOOKS: usize = 16;
/// How long files that changed must stand still.
const SETTLE: Duration = Duration::from_millis(300);
/// Most letters of a file's name in the line.
const MAX_NAME: usize = 80;
/// The widest the line gets, and the room of its cross.
const WIDEST: f32 = 720.0;
const CROSS: f32 = 26.0;

craft::ui::words! {
    /// The words of the line about a file another program changed.
    pub struct DiskWatchWords {
        /// `{name}` is the file's.
        changed: template "glyphcraftDiskWatch.changed" = "{name} was changed by another program";
        review: "glyphcraftDiskWatch.review" = "Review…";
        take_in: "glyphcraftDiskWatch.takeIn" = "Take In";
        dismiss: "glyphcraftDiskWatch.dismiss" = "Close this message";
    }
}

/// Where a look leaves what it saw, with the seconds it took.
type Landing = Arc<Mutex<Option<(Seen, f64)>>>;

/// The looks under way and what they found.
pub struct Watch {
    focused: bool,
    /// The document of each look under way, and its result to come.
    under_way: Vec<(u64, Landing)>,
    /// When each document may be looked at again.
    next: BTreeMap<u64, f64>,
    /// The state of each document's files the person was told of last.
    told: Vec<DiskState>,
    /// The documents whose line shows, the first one first.
    lines: Vec<u64>,
    /// Documents a save here failed for: what it left on disk is not another program's.
    ours: BTreeSet<u64>,
    settle: Duration,
}

impl Default for Watch {
    fn default() -> Self {
        Watch {
            focused: false,
            under_way: Vec::new(),
            next: BTreeMap::new(),
            told: Vec::new(),
            lines: Vec::new(),
            ours: BTreeSet::new(),
            settle: SETTLE,
        }
    }
}

impl Watch {
    /// The person dealt with what the line of document `doc` says.
    pub fn done(&mut self, doc: u64) {
        self.lines.retain(|line| *line != doc);
    }

    /// Takes the results of the looks that ended.
    fn land(&mut self, session: &Session, now: f64) {
        let mut ended = Vec::new();
        self.under_way.retain(|(doc, landing)| {
            // Read before the result: a thread that is gone leaves nothing any more.
            let gone = Arc::strong_count(landing) == 1;
            let result = landing.lock().ok().and_then(|mut l| l.take());
            if result.is_none() && !gone {
                return true;
            }
            // A thread that did not start, or did not come to its end, saw nothing.
            let (seen, took) = result.unwrap_or((Seen::Unknown, 0.0));
            ended.push((*doc, seen, took));
            false
        });
        for (doc, seen, took) in ended {
            self.next.insert(doc, now + EVERY.max(took * REST));
            match seen {
                Seen::Unknown => {}
                Seen::Same => {
                    self.ours.remove(&doc);
                    self.done(doc);
                    self.told.retain(|t| t.doc != doc);
                }
                Seen::Changed(state) => {
                    let ours = self.ours.remove(&doc);
                    if !state.applies(session) || self.told.iter().any(|t| t.same_state(&state)) {
                        continue;
                    }
                    self.told.retain(|t| t.doc != doc);
                    self.told.push(state);
                    // What changed the font's files may have changed those beside it.
                    session.look_again();
                    if !ours && !self.lines.contains(&doc) {
                        self.lines.push(doc);
                    }
                }
            }
        }
        self.told.retain(|state| state.applies(session));
        self.lines.retain(|doc| self.told.iter().any(|t| t.doc == *doc));
        let open = |doc: u64| session.documents().iter().any(|d| d.id == doc);
        self.next.retain(|doc, _| open(*doc));
        self.ours.retain(|doc| open(*doc));
    }

    /// The looks to start now; `gained`: the window just got the focus.
    fn due(&mut self, session: &Session, now: f64, gained: bool) -> Vec<(DiskLook, Landing)> {
        let ready = |watch: &Watch, doc: u64| {
            let rests = !gained && watch.next.get(&doc).is_some_and(|at| *at > now);
            !rests && watch.under_way.len() < MAX_LOOKS && watch.under_way.iter().all(|(at, _)| *at != doc)
        };
        // Asked in every frame: what to look at is worked out only when it is time for it.
        if !session.documents().iter().any(|d| d.stamp.is_some() && ready(self, d.id)) {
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

    /// The state whose line shows: the active document's before another one's.
    fn shown(&self, session: &Session) -> Option<&DiskState> {
        let active = session.active().map(|d| d.id).filter(|doc| self.lines.contains(doc));
        let doc = active.or_else(|| self.lines.first().copied())?;
        self.told.iter().find(|t| t.doc == doc)
    }
}

/// Every frame: takes what the looks saw and starts those that are due; nothing without [`GlyphCraftApp::disk_watch`].
pub fn logic(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    let Some(watch) = app.disk_watch.as_mut() else { return };
    let (now, focused) = ctx.input(|i| (i.time, i.focused));
    let gained = focused && !watch.focused;
    watch.focused = focused;
    watch.land(&app.session, now);
    if !focused {
        return;
    }
    let settle = watch.settle;
    for (look, landing) in watch.due(&app.session, now, gained) {
        let ctx = ctx.clone();
        let job = move || {
            let began = Instant::now();
            let seen = look.look(settle);
            if let Ok(mut l) = landing.lock() {
                *l = Some((seen, began.elapsed().as_secs_f64()));
            }
            drop(landing);
            ctx.request_repaint();
        };
        crate::jobs::spawn(&app.host, "files changed on disk", job);
    }
    ctx.request_repaint_after(Duration::from_secs_f64(EVERY));
}

/// After the save of the active document failed: files it wrote before it failed are no news.
pub fn after_error(app: &mut GlyphCraftApp, id: &str) {
    if matches!(id, "file.save" | "file.saveAs")
        && let Some(watch) = &mut app.disk_watch
        && let Some(doc) = app.session.active()
    {
        watch.ours.insert(doc.id);
        // A look that began before the save saw less than that.
        watch.under_way.retain(|(at, _)| *at != doc.id);
    }
}

/// The name of the file or folder in the line.
fn name(file: &Path) -> String {
    let name = file.file_name().map_or_else(|| file.to_string_lossy(), |name| name.to_string_lossy());
    if name.chars().count() <= MAX_NAME {
        return name.into_owned();
    }
    name.chars().take(MAX_NAME).chain(std::iter::once('…')).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Review,
    TakeIn,
    Dismiss,
}

impl Answer {
    /// Its name in the button's id, the same in every language.
    fn id(self) -> &'static str {
        match self {
            Answer::Review => "review",
            Answer::TakeIn => "takeIn",
            Answer::Dismiss => "dismiss",
        }
    }
}

/// Shows the line with its foot at `foot`, in the middle of the window `whole`. While a dialog waits for an answer it
/// does not show.
pub fn show(ui: &mut Ui, whole: Rect, foot: f32, app: &mut GlyphCraftApp) {
    if app.dialogs.modal || app.view.extensions.external.open {
        return;
    }
    let Some(state) = app.disk_watch.as_ref().and_then(|watch| watch.shown(&app.session)) else { return };
    let doc = state.doc;
    let words = Env::of(ui).words::<DiskWatchWords>();
    let text = words.changed.fill(&[("name", &name(&state.file))]);
    let look = &Look::of(ui);
    let area = egui::Area::new(Id::unique("glyphcraft.diskWatch")).order(egui::Order::Foreground).fixed_pos(whole.min);
    let answer = area.show(ui.ctx(), |ui| {
        let ink = look.paper;
        let answers = [(Answer::Review, words.review.as_str()), (Answer::TakeIn, words.take_in.as_str())]
            .map(|(answer, label)| (answer, label, ui.painter().layout_no_wrap(label.to_string(), font(size::TEXT), ink)));
        let ends: f32 = answers.iter().map(|(_, _, galley)| galley.size().x + 2.0 * gap::M).sum::<f32>() + CROSS;
        let room = (whole.width() - 2.0 * gap::XL).min(WIDEST);
        let said = ui.painter().layout(text.clone(), font(size::TEXT), ink, (room - ends - 2.0 * gap::L).max(CROSS));
        let wide = vec2(said.size().x + ends + 2.0 * gap::L, said.size().y.max(size::control()) + gap::M);
        let rect = Rect::from_min_size(pos2(whole.center().x - wide.x / 2.0, foot - wide.y), wide);
        ui.painter().rect_filled(rect, look.radius_menu, look.text);
        let mut x = rect.left() + gap::L;
        let at = pos2(x, rect.center().y - said.size().y / 2.0);
        x += said.size().x + gap::M;
        // The line keeps what is pressed on it from the canvas.
        let _ = ui.interact(rect, ui.scope_id().with("line"), egui::Sense::click());
        ui.painter().galley(at, said, ink);
        let mut pressed = None;
        for (answer, label, galley) in answers {
            let button = Rect::from_min_size(pos2(x, rect.center().y - size::control() / 2.0), vec2(galley.size().x + 2.0 * gap::M, size::control()));
            x = button.right();
            let response = kit::press(ui, button, ui.scope_id().with(answer.id()), label, true);
            if response.hovered() || response.has_focus() {
                ui.painter().rect_stroke(button, look.radius, egui::Stroke::new(1.0, ink), egui::StrokeKind::Inside);
            }
            ui.painter().galley(button.center() - galley.size() / 2.0, galley, ink);
            if response.clicked() {
                pressed = Some(answer);
            }
        }
        let cross = Rect::from_center_size(pos2(x + CROSS / 2.0, rect.center().y), vec2(CROSS, CROSS));
        icon::paint(ui.painter(), cross, Icon::Close, size::icon(), ink);
        if kit::press(ui, cross, ui.scope_id().with(Answer::Dismiss.id()), words.dismiss.as_str(), true).clicked() {
            pressed = Some(Answer::Dismiss);
        }
        pressed
    });
    let Some(answer) = answer.inner else { return };
    let action = match answer {
        Answer::Dismiss => {
            if let Some(watch) = &mut app.disk_watch {
                watch.done(doc);
            }
            return;
        }
        Answer::Review => None,
        Answer::TakeIn => Some("takeIn"),
    };
    let Some(index) = app.session.documents().iter().position(|d| d.id == doc) else { return };
    let params = action.map_or_else(|| json!({ "font": index }), |action| json!({ "font": index, "action": action }));
    app.sent.push(Msg::Shell(CommandRef::with_params(COMMAND.id, params)));
    ui.ctx().request_repaint();
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
#[path = "disk_watch_tests.rs"]
mod tests;
