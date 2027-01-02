//! 22.2.20 Links: the image files the font links to. At the left each file with the number of its glyphs, at the right the glyphs
//! that use the chosen one, each with its part of the picture.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Align2, Context, FontId, Rect, Ui, ViewportId, pos2, vec2};
use glyphcraft_kit::controls::{fresh, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::cmd::links as commands;
use glyphcraft_kit::engine::guard::catch_panic;
use glyphcraft_kit::engine::imagery::ImageFormat;
use glyphcraft_kit::engine::links::{Facts, Link, Trouble};
use glyphcraft_kit::engine::model::FileStore;
use glyphcraft_kit::state::PictureAt;
use glyphcraft_kit::{Cx, Label, Look, Part, Slow, Value, Way, count, gap, icons, json, own, size};
use glyphcraft_widgets::links::{Which, relink, told};
use glyphcraft_widgets::picture_file::{File, Pictures};

use crate::opened::{Opened, Spotted};

/// What the foot of the window calls the copying of files.
const COPY: &str = "Copy to Font Folder";

mod left;
mod right;

const SHOW: &str = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in Folder" };
/// The seconds between two looks at the files, and the least between two looks at a font that changes.
const EVERY: f64 = 2.0;
const LEAST: f64 = 0.3;
/// The longest side of a picture in the list, and of the one the glyphs show their parts of.
const SMALL: u32 = 256;
const LARGE: u32 = 4096;
/// How many of each are kept.
const SMALL_KEPT: usize = 200;
const LARGE_KEPT: usize = 3;

/// A linked file as it was seen last.
struct Row {
    link: Link,
    /// How many glyphs use it.
    glyphs: usize,
    /// `None` until the file is read.
    facts: Option<Facts>,
    /// As `links.list` names it; empty until the file is read.
    state: &'static str,
    /// The file is where a copy would go.
    there: bool,
    version: Option<u64>,
}

impl Row {
    fn name(&self) -> Label<'_> {
        match self.link.name() {
            "" => "No File".into(),
            name => own(name),
        }
    }

    fn used_by(&self) -> Label<'static> {
        count!(self.glyphs, "{n} glyph", "{n} glyphs")
    }

    fn is_wrong(&self) -> bool {
        !matches!(self.state, "ok" | "")
    }

    /// Whether there is a picture to show.
    fn is_drawn(&self) -> bool {
        matches!(self.state, "ok" | "changed" | "")
    }

    fn can_copy(&self) -> bool {
        !self.there && self.facts.as_ref().is_some_and(Facts::is_image)
    }

    /// The file on disk, when it is there.
    fn on_disk(&self) -> Option<&std::path::Path> {
        self.link.file.as_deref().filter(|_| !matches!(self.state, "missing" | ""))
    }

    fn file(&self, font: u64, side: u32) -> File {
        File { font, stored: self.link.stored.clone(), version: self.version, side }
    }

    fn use_at(&self, at: &PictureAt) -> Option<usize> {
        self.link.uses.iter().position(|one| one.glyph == at.glyph && one.layer == at.layer && one.spot.behind() == at.background)
    }
}

/// How far the thread that reads files is.
#[derive(Default)]
struct Reading {
    /// A file was read since the last look.
    news: AtomicBool,
    done: AtomicBool,
}

#[derive(Default)]
struct View {
    /// The font and its revision the rows are of.
    seen: Option<(u64, u64)>,
    rows: Vec<Row>,
    /// The files the font held then.
    held: Option<Arc<FileStore>>,
    /// Whether the font has a place for copies.
    has_place: bool,
    chosen: usize,
    /// The path in the font of the link to choose once the font has changed: its id is another one then.
    follow: Option<String>,
    cell: Option<usize>,
    reading: Option<Arc<Reading>>,
    /// The files the thread was given, as they were then.
    asked: Vec<(String, Option<u64>)>,
    words: String,
}

impl View {
    fn choose(&mut self, at: usize) {
        if self.chosen != at {
            (self.chosen, self.cell) = (at, None);
        }
    }

    fn has_news(&self) -> bool {
        self.reading.as_ref().is_some_and(|reading| reading.news.load(Ordering::Acquire))
    }

    /// Looks at the font, when it has changed, and at the files. None is read here: a large scan takes a while.
    fn look(&mut self, session: &Session, ctx: &Context, window: ViewportId) {
        let Some(doc) = session.active() else { return };
        let (now, held) = ((doc.id, doc.revision), Arc::clone(&doc.font.files));
        let same_held = self.held.as_ref().is_some_and(|files| Arc::ptr_eq(files, &held));
        let done = self.reading.as_ref().is_some_and(|reading| {
            reading.news.store(false, Ordering::Release);
            reading.done.load(Ordering::Acquire)
        });
        let old = std::mem::take(&mut self.rows);
        let chosen = old.get(self.chosen).map(|row| row.link.id.clone());
        let mut known: HashMap<String, (Option<u64>, Facts)> = HashMap::new();
        let mut kept = Vec::with_capacity(old.len());
        for Row { link, facts, version, .. } in old {
            // To ask for the version of a file the font holds is to go through all of it.
            if let Some(facts) = facts.filter(|_| link.held && same_held) {
                known.insert(link.stored.clone(), (version, facts));
            }
            kept.push(link);
        }
        let links = if self.seen == Some(now) { kept } else { session.links().unwrap_or_default() };
        if self.seen != Some(now) {
            let followed = self.follow.take().and_then(|path| session.find_link(&links, &path)).map(|link| link.id.clone());
            let wanted = followed.or(chosen.clone());
            let at = wanted.as_ref().and_then(|id| links.iter().position(|link| link.id == *id));
            // Where the file is gone, as its last glyph was deleted, the next one takes its place.
            if at.is_none() || wanted != chosen {
                self.cell = self.cell.filter(|_| at.is_some());
            }
            self.chosen = at.unwrap_or(self.chosen).min(links.len().saturating_sub(1));
        }

        let place = commands::place(session);
        let assets = session.assets();
        let mut unread = Vec::new();
        for link in links {
            let (version, mut facts) = match known.remove(&link.stored) {
                Some((version, facts)) => (version, Some(facts)),
                None => (assets.version(&link.stored), session.link_facts_kept(&link.stored)),
            };
            if facts.is_none() {
                // One the thread could not finish, and that is no other file since.
                if done && self.asked.iter().any(|(stored, then)| *stored == link.stored && *then == version) {
                    let trouble = Some((Trouble::Unreadable, "the file cannot be read".to_owned()));
                    facts = Some(Facts { format: ImageFormat::Other, pixels: None, linked: None, trouble });
                } else {
                    unread.push((link.stored.clone(), version));
                }
            }
            let state = facts.as_ref().map_or("", |facts| commands::state(session, &link, facts));
            let there = place.as_ref().is_some_and(|place| commands::is_there(place, &link));
            self.rows.push(Row { glyphs: link.glyphs().len(), link, facts, state, there, version });
        }
        (self.seen, self.held, self.has_place) = (Some(now), Some(held), place.is_some());

        if done {
            self.reading = None;
        }
        if self.reading.is_none() && !unread.is_empty() {
            let readers: Vec<_> = unread.iter().map(|(stored, _)| session.link_reader(stored)).collect();
            self.asked = unread;
            let reading = Arc::new(Reading::default());
            let (told, again) = (Arc::clone(&reading), ctx.clone());
            let work = move || {
                for read in readers {
                    // What is found is kept in the session.
                    if catch_panic(std::panic::AssertUnwindSafe(read)).is_err() {
                        log::warn!("a linked file could not be read");
                    }
                    told.news.store(true, Ordering::Release);
                    again.request_repaint_of(window);
                }
                told.done.store(true, Ordering::Release);
                told.news.store(true, Ordering::Release);
                again.request_repaint_of(window);
            };
            match std::thread::Builder::new().name("linked files".to_owned()).spawn(work) {
                Ok(_) => self.reading = Some(reading),
                Err(e) => self.words = format!("The files could not be read: {e}"),
            }
        }
        ctx.request_repaint_of(window);
    }
}

/// What was done in the window.
enum Deed {
    Choose(usize),
    Cell(usize),
    /// Opens the glyph of a cell.
    Open(usize),
    Show(usize),
    Relink(usize),
    Update(usize),
    Copy(usize),
    CopyAll,
}

pub struct Links {
    of: Option<u64>,
    view: Rc<RefCell<View>>,
    /// When the files were looked at last, and whether the window had the focus then.
    looked: Option<f64>,
    focused: bool,
    small: Pictures,
    large: Pictures,
    opened: Opened,
}

impl Default for Links {
    fn default() -> Links {
        Links {
            of: None,
            view: Rc::default(),
            looked: None,
            focused: false,
            small: Pictures::new(SMALL_KEPT),
            large: Pictures::new(LARGE_KEPT),
            opened: Opened::default(),
        }
    }
}

impl Part for Links {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = Links { of: Some(doc.id), ..Links::default() };
        }
        self.keep_up(ui, cx, (doc.id, doc.revision));
        self.small.take_in(ui);
        self.large.take_in(ui);

        let all = ui.available_rect_before_wrap().expand(gap::m());
        let mut deeds = Vec::new();
        {
            let view = self.view.borrow();
            if view.seen.is_none() {
                return;
            }
            let Some(row) = view.rows.get(view.chosen) else { return nothing(ui, all) };
            let way = Way::of(all);
            let left = way.rect(Rect::from_min_size(all.min, vec2(left::WIDTH, all.height())));
            let right = way.rect(Rect::from_min_max(pos2(all.left() + left::WIDTH, all.top()), all.max));
            ui.push_id(doc.id, |ui| {
                // The chosen one first: its glyphs wait for it.
                right::show(ui, cx, right, &view, row, (&self.small, &mut self.large), &mut deeds);
                left::show(ui, cx, left, &view, &mut self.small, self.large.is_idle(), &mut deeds);
            });
        }
        for deed in deeds {
            self.act(cx, deed);
        }
    }
}

/// The font has no links.
fn nothing(ui: &Ui, rect: Rect) {
    let look = Look::of(ui);
    icons::paint(ui.painter(), rect.center() - vec2(0.0, 16.0), "picture", 44.0, look.quiet);
    let words = Rect::from_center_size(rect.center() + vec2(0.0, 24.0), vec2(rect.width(), size::control()));
    words_in(ui, words, "No Linked Pictures", FontId::proportional(size::TITLE), look.text, Align2::CENTER_CENTER);
}

impl Links {
    /// Looks again when the font or a file may be another one, and chooses the picture *Show in Links* is about.
    fn keep_up(&mut self, ui: &Ui, cx: &Cx<'_>, now: (u64, u64)) {
        let (time, focused) = ui.input(|input| (input.time, input.viewport().focused.unwrap_or(false)));
        let came = focused && !self.focused;
        self.focused = focused;
        let (anew, news) = {
            let view = self.view.borrow();
            (view.seen != Some(now), view.has_news())
        };
        let since = self.looked.map_or(f64::INFINITY, |looked| time - looked);
        if fresh(ui) && (since >= EVERY || came || since >= LEAST && (anew || news)) {
            self.looked = Some(time);
            let (view, ctx, window) = (Rc::clone(&self.view), ui.ctx().clone(), ui.ctx().viewport_id());
            cx.work(move |session, _, _| {
                view.borrow_mut().look(session, &ctx, window);
                None
            });
        }
        let wait = if anew || news { LEAST } else { EVERY };
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));

        if let Some(at) = cx.stand.linked_at.as_ref().filter(|_| !anew) {
            let mut view = self.view.borrow_mut();
            let found = view.rows.iter().enumerate().find_map(|(row, one)| Some((row, one.use_at(at)?)));
            if let Some((row, cell)) = found {
                (view.chosen, view.cell) = (row, Some(cell));
            }
            cx.desk(|_, stand| stand.linked_at = None);
        }
    }

    fn act(&mut self, cx: &Cx<'_>, deed: Deed) {
        let mut view = self.view.borrow_mut();
        let id = |at: usize| view.rows.get(at).map(|row| row.link.id.clone());
        match deed {
            Deed::Choose(at) => view.choose(at),
            Deed::Cell(at) => view.cell = Some(at),
            Deed::Open(at) => {
                view.cell = Some(at);
                let Some(one) = view.rows.get(view.chosen).and_then(|row| row.link.uses.get(at)).cloned() else { return };
                let layer = (one.layer != one.master).then_some(one.layer);
                self.opened
                    .spot(cx, Spotted { glyph: one.glyph, master: Some(one.master), layer, background: one.spot.behind(), ..Spotted::default() });
            }
            Deed::Show(at) => {
                if let Some(file) = view.rows.get(at).and_then(Row::on_disk) {
                    cx.show_in_folder(file);
                }
            }
            Deed::Relink(at) => {
                let Some(row) = view.rows.get(at) else { return };
                let (link, name, kept) = (row.link.id.clone(), row.name().shown().to_owned(), Rc::clone(&self.view));
                view.choose(at);
                view.words.clear();
                relink(cx, Which::Link(link), &name, move |path, words| {
                    let mut view = kept.borrow_mut();
                    view.follow = path;
                    view.words = words.unwrap_or_default();
                    None
                });
            }
            Deed::Update(at) => {
                let Some(id) = id(at) else { return };
                drop(view);
                self.run(cx, "Update Links", "links.update", json!({ "links": [id] }));
            }
            Deed::Copy(at) => {
                let Some(id) = id(at) else { return };
                drop(view);
                self.run(cx, COPY, "links.copyToFontFolder", json!({ "links": [id] }));
            }
            Deed::CopyAll => {
                drop(view);
                self.run(cx, COPY, "links.copyToFontFolder", json!({}));
            }
        }
    }

    fn run(&self, cx: &Cx<'_>, name: &str, command: &'static str, params: Value) {
        let view = Rc::clone(&self.view);
        cx.slow(Slow::new(name, command, params).then(move |done, _, _| {
            let (reply, words) = told(done);
            let mut view = view.borrow_mut();
            let chosen = view.rows.get(view.chosen).map(|row| row.link.id.clone());
            let copies = reply["copied"].as_array().into_iter().flatten();
            let copy = copies.into_iter().find(|one| one["link"].as_str() == chosen.as_deref());
            view.follow = copy.and_then(|one| one["path"].as_str()).map(str::to_owned);
            view.words = words.unwrap_or_default();
            None
        }));
    }
}
