//! What was read, and the work on it. Everything that changes the reading is a job; one runs at a time, beside the window.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use egui::{ColorImage, Context, Ui, ViewportId};
use glyphcraft_geom::Point;
use glyphcraft_kit::engine::guard::catch_panic_in;
use glyphcraft_kit::engine::model::PageWork;
use glyphcraft_kit::engine::page_work;
use glyphcraft_scan::reading::{DOUBTFUL, Letter, Line, Place, Reading, Repair};
use glyphcraft_scan::{Error, Kind, Picture, ink, page};
use glyphcraft_widgets::files_in::Kept;

use crate::read::{self, Source};
use crate::window::glyph_data;

/// A page in the window. Its number stays the same while pages come and go.
#[derive(Clone)]
pub struct Sheet {
    pub id: u64,
    pub name: Arc<str>,
    pub source: Arc<Source>,
    /// The size of a pixel of the page in the units of its file.
    pub unit: f64,
    /// The checksum of its file when it was read.
    pub sum: Arc<str>,
    /// The label the font has for the pages it was read with.
    pub set: Option<String>,
    /// What the font had of the work on it then.
    pub work: Option<Arc<PageWork>>,
    pub small: Arc<ColorImage>,
    pub lines: Arc<Vec<Line>>,
    /// Changes when the straight page is made again.
    pub drawn: u64,
}

/// What the font keeps of pages, for those that are read.
#[derive(Clone, Default)]
pub struct Bring {
    pub kept: Arc<Vec<Kept>>,
    /// The pages that follow in the file are left out.
    pub only: bool,
}

impl Bring {
    pub fn of(&self, source: &Source) -> Option<&Kept> {
        self.kept.iter().find(|page| Source::of(page).is(source))
    }
}

#[derive(Clone)]
pub struct State {
    pub reading: Arc<Reading>,
    pub sheets: Vec<Sheet>,
    /// Every place of every name.
    pub examples: Arc<BTreeMap<String, Vec<Place>>>,
    /// Changes with each job.
    pub version: u64,
}

impl Default for State {
    fn default() -> Self {
        State { reading: Arc::new(Reading::new(Kind::Print)), sheets: Vec::new(), examples: Arc::default(), version: 0 }
    }
}

impl State {
    pub fn place(&self, sheet: u64) -> Option<usize> {
        self.sheets.iter().position(|own| own.id == sheet)
    }

    pub fn letter(&self, (scan, line, letter): Place) -> Option<&Letter> {
        self.sheets.get(scan)?.lines.get(line)?.letters.get(letter)
    }

    /// The line a point of the scan belongs to.
    pub fn line_at(&self, scan: usize, at: Point) -> Option<usize> {
        self.reading.line_at(scan, at)
    }

    /// A point of the scan that finds the line again.
    pub fn point_of(&self, scan: usize, line: usize) -> Option<Point> {
        self.reading.middle(scan, line)
    }

    fn renew(&mut self) {
        let lines: Vec<Vec<Line>> = (0..self.sheets.len()).map(|scan| self.reading.lines(scan)).collect();
        for (sheet, lines) in self.sheets.iter_mut().zip(lines) {
            sheet.lines = Arc::new(lines);
        }
        self.examples = Arc::new(self.reading.examples());
    }
}

pub fn doubtful(doubt: f64) -> bool {
    doubt >= DOUBTFUL
}

/// The x-height and the height of the capitals of the master.
pub type Heights = Option<(f64, f64)>;

#[derive(Clone)]
pub enum Job {
    Add(Source, Heights, Bring),
    Remove(u64),
    Set(u64, page::Settings, ink::Settings),
    Kind(Kind),
    /// What the line at a point of the scan says.
    Type(u64, Point, Option<String>),
    Paste(u64, String),
    Repair(u64, Repair),
}

impl Job {
    /// The step holds new pictures of pages.
    pub fn is_heavy(&self) -> bool {
        matches!(self, Job::Add(..) | Job::Remove(_) | Job::Set(..) | Job::Kind(_))
    }

    fn sheet(&self) -> Option<u64> {
        match self {
            Job::Remove(id) | Job::Set(id, ..) | Job::Type(id, ..) | Job::Paste(id, _) | Job::Repair(id, _) => Some(*id),
            Job::Add(..) | Job::Kind(_) => None,
        }
    }
}

struct Asked {
    job: Job,
    /// Jobs of one group are one step of Undo: files added together.
    group: u64,
}

/// What a job made of the state.
struct Made {
    state: State,
    /// The page to show.
    show: Option<u64>,
    next: Option<Job>,
    /// What is to be said of it all the same.
    note: Option<String>,
}

struct Running {
    asked: Asked,
    cancel: Arc<AtomicBool>,
    made: Slot,
    since: f64,
}

/// A job that is done, for the window.
pub struct Done {
    pub job: Job,
    pub group: u64,
    pub result: Result<(State, Option<u64>), String>,
    pub note: Option<String>,
}

#[derive(Default)]
pub struct Work {
    waiting: VecDeque<Asked>,
    running: Option<Running>,
    groups: u64,
}

/// A ring is shown from this many seconds of work on.
const SHORT: f64 = 0.25;

impl Work {
    pub fn group(&mut self) -> u64 {
        self.groups += 1;
        self.groups
    }

    pub fn ask(&mut self, job: Job) {
        let group = self.group();
        self.ask_in(job, group);
    }

    pub fn ask_in(&mut self, job: Job, group: u64) {
        // Only the last of several values for one setting counts.
        self.waiting.retain(|asked| match (&asked.job, &job) {
            (Job::Set(one, ..), Job::Set(other, ..)) => one != other,
            (Job::Kind(_), Job::Kind(_)) => false,
            _ => true,
        });
        self.waiting.push_back(Asked { job, group });
    }

    fn jobs(&self) -> impl DoubleEndedIterator<Item = &Job> {
        self.running.iter().map(|running| &running.asked.job).chain(self.waiting.iter().map(|asked| &asked.job))
    }

    pub fn is_idle(&self) -> bool {
        self.running.is_none() && self.waiting.is_empty()
    }

    /// The files that are still to be read.
    pub fn to_come(&self) -> Vec<String> {
        self.jobs().filter_map(|job| if let Job::Add(source, ..) = job { Some(source.name()) } else { None }).collect()
    }

    pub fn adds(&self) -> bool {
        self.running.as_ref().is_some_and(|running| matches!(running.asked.job, Job::Add(..)))
    }

    /// Whether the page is worked on for longer than a moment.
    pub fn is_busy(&self, ui: &Ui, sheet: u64) -> bool {
        let Some(running) = &self.running else { return false };
        let of_it = match &running.asked.job {
            Job::Add(..) => false,
            Job::Kind(_) => true,
            job => job.sheet() == Some(sheet),
        };
        let late = ui.input(|input| input.time) - running.since > SHORT;
        if of_it && !late {
            ui.ctx().request_repaint_after_secs(SHORT as f32);
        }
        of_it && late
    }

    /// What the settings of a page will be.
    pub fn settings(&self, sheet: u64) -> Option<(page::Settings, ink::Settings)> {
        self.jobs().rev().find_map(|job| match job {
            Job::Set(id, page, ink) if *id == sheet => Some((*page, *ink)),
            _ => None,
        })
    }

    pub fn kind(&self) -> Option<Kind> {
        self.jobs().rev().find_map(|job| if let Job::Kind(kind) = job { Some(*kind) } else { None })
    }

    /// The texts typed on a page that are not in its lines yet.
    pub fn typed(&self, sheet: u64) -> Vec<(Point, Option<String>)> {
        let typed = |job: &Job| match job {
            Job::Type(id, at, text) if *id == sheet => Some((*at, text.clone())),
            _ => None,
        };
        self.jobs().filter_map(typed).collect()
    }

    pub fn repairs(&self, sheet: u64) -> bool {
        self.jobs().any(|job| matches!(job, Job::Repair(id, _) if *id == sheet))
    }

    /// Takes the last thing asked for back that isn't done: gives its group.
    pub fn take_back(&mut self) -> Option<u64> {
        let group = self.waiting.back().or(self.running.as_ref().map(|running| &running.asked))?.group;
        self.waiting.retain(|asked| asked.group != group);
        if self.running.as_ref().is_some_and(|running| running.asked.group == group) {
            self.stop();
        }
        Some(group)
    }

    fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn stop_all(&mut self) {
        self.waiting.clear();
        self.stop();
    }

    /// Takes what is done and starts what is next, on `state`.
    pub fn go_on(&mut self, ui: &Ui, state: &State) -> Option<Done> {
        if let Some(running) = &self.running {
            // Read first: a thread that ends between the two has left its answer.
            let over = Arc::strong_count(&running.made) == 1;
            let made = running.made.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            let made = made.or_else(|| over.then(|| Err("The page could not be read".to_owned())))?;
            let Running { asked: Asked { job, group }, .. } = self.running.take()?;
            let note = made.as_ref().ok().and_then(|made| made.note.clone());
            let result = made.map(|made| {
                if let Some(next) = made.next {
                    self.waiting.push_front(Asked { job: next, group });
                }
                (made.state, made.show)
            });
            ui.ctx().request_repaint();
            return Some(Done { job, group, result, note });
        }
        let asked = self.waiting.pop_front()?;
        let (cancel, made) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
        let since = ui.input(|input| input.time);
        start(ui.ctx().clone(), ui.ctx().viewport_id(), asked.job.clone(), state.clone(), Arc::clone(&cancel), Arc::clone(&made));
        self.running = Some(Running { asked, cancel, made, since });
        None
    }
}

/// No two states have the same version, also after Undo.
static VERSIONS: AtomicU64 = AtomicU64::new(1);

type Slot = Arc<Mutex<Option<Result<Made, String>>>>;

fn start(ctx: Context, viewport: ViewportId, job: Job, state: State, cancel: Arc<AtomicBool>, made: Slot) {
    beside("trace pages", move || {
        let stop = || cancel.load(Ordering::Relaxed);
        let result = catch_panic_in("trace pages", || run(&job, state, &stop)).unwrap_or_else(|_| Err("The page could not be read".to_owned()));
        *made.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
        drop(made);
        ctx.request_repaint_of(viewport);
    });
}

/// Does work on a thread of its own.
#[cfg(not(target_arch = "wasm32"))]
pub fn beside(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.to_owned()).spawn(work) {
        log::warn!("no thread for {name}: {e}");
    }
}

#[cfg(target_arch = "wasm32")]
pub fn beside(_name: &str, work: impl FnOnce()) {
    work();
}

fn words(error: &Error) -> String {
    glyphcraft_kit::sentence(&error.to_string())
}

fn run(job: &Job, mut state: State, stop: &dyn Fn() -> bool) -> Result<Made, String> {
    let gone = || "That page was removed".to_owned();
    let as_before = state.version;
    let version = VERSIONS.fetch_add(1, Ordering::Relaxed);
    state.version = version;
    let mut reading = Reading::clone(&state.reading);
    let (mut show, mut next, mut note) = (None, None, None);
    let place = match job.sheet() {
        Some(id) => state.place(id).ok_or_else(gone)?,
        None => 0,
    };
    match job {
        Job::Add(source, heights, bring) => {
            let named = |why: String| format!("{}: {why}", source.name());
            let Some(scanned) = read::read(source).map_err(named)? else {
                if bring.only {
                    return Err(format!("{} is missing", source.name()));
                }
                state.version = as_before;
                return Ok(Made { state, show: None, next: None, note: None });
            };
            if stop() {
                return Err(String::new());
            }
            let kept = bring.of(source);
            let work = kept.map(|page| &page.work);
            if work.and_then(|work| work.sum.as_deref()).is_some_and(|sum| *sum != *scanned.sum) {
                note = Some(format!("{} has changed", source.name()));
            }
            if state.sheets.is_empty() {
                reading = Reading::new(work.map_or(reading.kind(), |work| page_work::kind_of(work)));
                if let Some((x_height, capitals)) = *heights {
                    reading.for_font(x_height, capitals);
                }
            }
            if scanned.more && !bring.only {
                next = Some(Job::Add(Source { index: source.index + 1, ..source.clone() }, *heights, bring.clone()));
            }
            let letter = glyph_data().filter(|_| source.index == 0).and_then(|data| page_work::letter_of_file(data, &source.file));
            // Read as the other kind, it would lose what was chosen and set on it.
            if work.is_some_and(|work| page_work::kind_of(work) != reading.kind()) {
                state.version = as_before;
                return Ok(Made { state, show: None, next, note: Some(page_work::other_kind(&[source.name()], reading.kind())) });
            }
            let size = (scanned.picture.width(), scanned.picture.height());
            let (page, ink) = work.map(|work| page_work::settings(work, size)).unwrap_or_default();
            match reading.add_called(Picture::clone(&scanned.picture), letter.as_deref(), page, ink, stop) {
                Ok(scan) => {
                    if let Some(work) = work {
                        reading.restore(scan, &page_work::before(work, size), stop).map_err(|e| named(e.to_string()))?;
                    }
                    let id = version;
                    let (name, small) = (source.name().into(), scanned.small);
                    let (source, unit, sum) = (Arc::new(source.clone()), scanned.unit, scanned.sum);
                    let set = kept.and_then(|page| page.set.clone());
                    state.sheets.push(Sheet { id, name, source, unit, sum, set, work: work.cloned(), small, lines: Arc::default(), drawn: version });
                    show = Some(id);
                }
                // An empty page of a book.
                Err(Error::NoText) if !bring.only && (scanned.more || source.index > 0) => {}
                Err(e) => return Err(named(e.to_string())),
            }
        }
        Job::Remove(_) => {
            reading.remove(place);
            state.sheets.remove(place);
            show = state.sheets.get(place.min(state.sheets.len().saturating_sub(1))).map(|sheet| sheet.id);
        }
        Job::Set(id, page, ink) => {
            reading.set(place, *page, *ink, stop).map_err(|e| words(&e))?;
            if let Some(sheet) = state.sheets.get_mut(place) {
                sheet.drawn = version;
            }
            show = Some(*id);
        }
        Job::Kind(kind) => reading.set_kind(*kind, stop).map_err(|e| words(&e))?,
        Job::Type(id, at, text) => {
            let line = state.line_at(place, *at).ok_or_else(gone)?;
            reading.type_line(place, line, text.as_deref(), stop).map_err(|e| words(&e))?;
            show = Some(*id);
        }
        Job::Paste(id, text) => {
            reading.paste(place, text, stop).map_err(|e| words(&e))?;
            show = Some(*id);
        }
        Job::Repair(id, repair) => {
            if !reading.repair(place, repair.clone(), stop).map_err(|e| words(&e))? {
                return Err(String::new());
            }
            show = Some(*id);
        }
    }
    state.reading = Arc::new(reading);
    state.renew();
    Ok(Made { state, show, next, note })
}
