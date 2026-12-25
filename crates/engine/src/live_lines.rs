//! The shaper of lines of text in the font as it is now, at any place on its axes, after every edit without a new
//! build (row `textPreview.layout`; `docs/engine-api.md` › Lines of text).
//!
//! [`shaper`] keeps a few builds of the preview font ([`glyphcraft_compile::live::LiveBase`]) and brings the glyphs a
//! caller shows up to date in one of them: the build of the first master for every place where the font allows it, else
//! one of the place itself. An edit a build cannot follow (a new or renamed glyph, a changed feature, a removed
//! kerning pair) takes a new build, and so does another state of an included file ([`crate::kept_files`]). The builds last
//! used stay, so undoing such an edit finds the build before it.
//!
//! A window does not wait for a build: [`shaper_now`] gives it back as [`Wanted`], to run on another thread, and
//! [`shapers_before`] has what shapes the lines meanwhile.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use glyphcraft_compile::live::{LiveBase, LivePlace, one_base};
use glyphcraft_compile::{CompileError, Options};
use glyphcraft_model::{Font, Target};
use glyphcraft_textlayout::PreviewShaper;

use crate::cmd::preview_line::Place;
use crate::file_access::{PerReader, Reader};
use crate::kept_files::IncludesSeen;
use crate::preview_shapers::{build_options, shaper_of};
use crate::{EngineError, Result, Session};

/// Builds kept. In a font whose code reads the axes each place that shows has one, and a canvas has up to 40 lines, each at a
/// place of its own: with fewer builds than places the oldest would go before all are there, and none would ever be done.
const MAX_BASES: usize = 48;
/// Most builds of one call: of the first master, of the place itself, and of the font as it is when a kept build of the
/// place follows it in structure alone.
const MAX_BUILDS: usize = 4;
/// Shapers of a few glyphs kept, and reasons why there is none.
const MAX_LIVE: usize = 16;
/// Most glyphs a kept shaper's are joined to, for the lines asked for one after the other.
const MAX_JOINED: usize = 4_000;

/// A shaper, or why the text is not shaped.
pub type Made = std::result::Result<Arc<PreviewShaper>, String>;

/// A build with its shapers.
struct Base {
    live: LiveBase,
    /// It also finds the glyphs of a line. A font without `GPOS` would find others: without a `mark` feature a shaper
    /// puts a Hebrew letter and its point together (U+FB2A for shin and its dot) where the font has that glyph.
    full: Arc<PreviewShaper>,
}

struct KeptBase {
    doc: u64,
    base: Arc<Base>,
    /// The last revision and included files asked about, and whether the build follows them.
    answer: ((u64, u64), bool),
}

/// What was made for some glyphs of a document's revision at a place.
struct Live {
    doc: u64,
    /// The revision, and the included files ([`IncludesSeen::key`]).
    state: (u64, u64),
    place: LivePlace,
    /// The glyphs it holds; `None`: every glyph.
    gids: Option<BTreeSet<u16>>,
    made: Made,
}

#[derive(Default)]
struct Slot {
    lines: PerReader<Lines>,
    built: usize,
}

/// What was made for one reader, newest last.
#[derive(Default)]
struct Lines {
    bases: VecDeque<KeptBase>,
    live: VecDeque<Live>,
}

/// How many times this session built a whole preview font for lines of text.
pub fn builds(s: &Session) -> usize {
    s.slot::<Slot>().map_or(0, |slot| slot.built)
}

/// The document's state a call works on.
struct Now {
    doc: u64,
    revision: u64,
    font: Arc<Font>,
    options: Options,
    /// The files the feature code includes.
    includes: Arc<IncludesSeen>,
}

impl Now {
    /// The revision and the included files.
    fn state(&self) -> (u64, u64) {
        (self.revision, self.includes.key)
    }
}

/// A build that lines wait for ([`shaper_now`]). It holds what it reads, so it can run on any thread; the session
/// takes the result with [`keep_built`].
pub struct Wanted {
    now: Now,
    place: LivePlace,
    /// The first master, whose build may serve the place as well.
    first: Option<LivePlace>,
}

/// What came of a [`Wanted`].
pub struct Built {
    reader: Reader,
    doc: u64,
    /// The revision and the included files it read.
    state: (u64, u64),
    at: LivePlace,
    base: std::result::Result<Arc<Base>, String>,
}

/// What a look at the kept builds found.
enum Found {
    Made(Made),
    /// It takes a build: of the first master, if there is one and it serves every place, else of the place asked for.
    Build(Option<LivePlace>),
}

/// The shaper of the active document at `place` for lines that show the glyphs `shown` finds with the shaper it is given,
/// which knows every glyph and substitution; the positions it gives are those of an earlier state of the font.
pub fn shaper(s: &mut Session, place: &Place, shown: &mut dyn FnMut(&PreviewShaper) -> Vec<u16>) -> Result<Made> {
    for _ in 0..MAX_BUILDS {
        match shaper_now(s, place, shown)? {
            Ok(made) => return Ok(made),
            Err(wanted) => {
                let built = wanted.run()?;
                keep_built(s, built);
            }
        }
    }
    Ok(Err("its layout tables cannot be kept".into()))
}

/// [`shaper`] without building a whole font: `Err` is the build it takes.
pub fn shaper_now(
    s: &mut Session,
    place: &Place,
    shown: &mut dyn FnMut(&PreviewShaper) -> Vec<u16>,
) -> Result<std::result::Result<Made, Box<Wanted>>> {
    let options = build_options(s)?;
    let doc = s.doc()?;
    let now = Now { doc: doc.id, revision: doc.revision, font: Arc::clone(&doc.font), options, includes: s.includes_seen(doc) };
    let place = live_place(place);
    Ok(match find(s, &now, &place, shown)? {
        Found::Made(made) => Ok(made),
        Found::Build(first) => Err(Box::new(Wanted { now, place, first })),
    })
}

fn live_place(place: &Place) -> LivePlace {
    match place {
        Place::Master(id) => LivePlace::Target(Target::Master(id.clone())),
        Place::Instance(i) => LivePlace::Target(Target::Instance(*i)),
        Place::Location(at) => LivePlace::Location(at.clone()),
    }
}

/// The shapers there are for the active document at `place`, whether or not they follow the font as it is now: the last
/// one made for the place, which holds only the glyphs named beside it, then the last build, of the place if there is one.
pub(crate) fn shapers_before(s: &Session, place: &Place) -> Vec<(Arc<PreviewShaper>, Option<BTreeSet<u16>>)> {
    let (Some(doc), Some(slot)) = (s.active().map(|d| d.id), s.slot::<Slot>().and_then(|slot| slot.lines.get())) else { return Vec::new() };
    let place = live_place(place);
    let made = slot.live.iter().rev().filter(|l| l.doc == doc && l.place == place);
    let made = made.filter_map(|l| Some((Arc::clone(l.made.as_ref().ok()?), l.gids.clone())));
    let bases = || slot.bases.iter().rev().filter(move |k| k.doc == doc).map(|k| &k.base);
    let base = bases().find(|b| *b.live.place() == place).or_else(|| bases().next());
    made.take(1).chain(base.map(|b| (Arc::clone(&b.full), None))).collect()
}

impl Wanted {
    /// Builds the font.
    pub fn run(&self) -> Result<Built> {
        let now = &self.now;
        let at = self.first.as_ref().filter(|_| one_base(&now.font, now.includes.included.as_ref())).unwrap_or(&self.place);
        let base = match LiveBase::build(&now.font, at, &now.options, now.includes.included.clone()) {
            Ok(live) => Base::of(live).map(Arc::new),
            Err(CompileError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => Err(e.to_string()),
        };
        // A stopped build says nothing of the document.
        crate::work::check()?;
        Ok(Built { reader: Reader::here(), doc: now.doc, state: now.state(), at: at.clone(), base })
    }

    /// What to keep when the build stopped for the reason `why`: the lines of this revision stay unshaped.
    pub fn failed(&self, why: String) -> Built {
        Built { reader: Reader::here(), doc: self.now.doc, state: self.now.state(), at: self.place.clone(), base: Err(why) }
    }
}

impl Base {
    fn of(live: LiveBase) -> std::result::Result<Base, String> {
        Ok(Base { full: shaper_of(live.full())?, live })
    }
}

/// Keeps `built` for the lines of its document, however far the document has moved on: a build is asked at each
/// revision whether it follows the font as it is now, and a reason why there is none holds for its revision only. One that
/// was made for another reader than the calling thread works for is dropped.
pub fn keep_built(s: &mut Session, built: Built) {
    if built.reader != Reader::here() {
        return;
    }
    let Some(state) = s.documents().iter().find(|d| d.id == built.doc).map(|d| (d.revision, s.includes_seen(d).key)) else { return };
    let slot = s.slot_mut::<Slot>();
    slot.built += 1;
    let lines = slot.lines.get_mut();
    match built.base {
        Ok(base) => {
            while lines.bases.len() >= MAX_BASES {
                lines.bases.pop_front();
            }
            lines.bases.push_back(KeptBase { doc: built.doc, base, answer: (built.state, true) });
        }
        Err(why) if state == built.state => {
            let _ = keep(s, (built.doc, built.state), built.at, None, Err(why));
        }
        Err(_) => {}
    }
}

fn find(s: &mut Session, now: &Now, place: &LivePlace, shown: &mut dyn FnMut(&PreviewShaper) -> Vec<u16>) -> Result<Found> {
    if let Some(whole) = kept(s, now, place).find(|l| l.gids.is_none()) {
        return Ok(Found::Made(whole.made.clone()));
    }
    let of = (now.doc, now.state());
    let mut tries: Vec<(LivePlace, Arc<Base>)> = Vec::new();
    let mut open = None;
    if let Some(first) = now.font.masters.first().map(|m| LivePlace::Target(Target::Master(m.id.clone())))
        && first != *place
    {
        match kept_base(s, now, &first) {
            Some(base) if base.live.serves(&now.font, place) => tries.push((first, base)),
            Some(_) => {}
            // A build that failed at this revision would fail again.
            None if kept(s, now, &first).any(|l| l.made.is_err()) => {}
            None => open = Some(first),
        }
    }
    if let Some(base) = kept_base(s, now, place) {
        tries.push((place.clone(), base));
        open = None;
    }
    for (at, base) in tries {
        if at == *place && base.live.is_of(&now.font) {
            return Ok(Found::Made(keep(s, of, at, None, Ok(Arc::clone(&base.full)))));
        }
        let asked: BTreeSet<u16> = shown(&base.full).into_iter().collect();
        let held = |l: &&Live| l.gids.as_ref().is_some_and(|gids| asked.is_subset(gids));
        if let Some(live) = kept(s, now, place).find(held) {
            return Ok(Found::Made(live.made.clone()));
        }
        // The next line of a window mostly shows glyphs of the one before it.
        let before = kept(s, now, place).filter_map(|l| l.gids.as_ref()).next_back();
        let gids = match before {
            Some(before) if before.len().saturating_add(asked.len()) <= MAX_JOINED => before.union(&asked).copied().collect(),
            _ => asked,
        };
        let list: Vec<u16> = gids.iter().copied().collect();
        let bytes = match base.live.font_for(&now.font, place, &list) {
            Ok(bytes) => bytes,
            Err(CompileError::Cancelled) => return Err(EngineError::Cancelled),
            // The build of the place says what is wrong.
            Err(_) => None,
        };
        crate::work::check()?;
        if let Some(live) = bytes.and_then(|bytes| base.full.with_bytes(Arc::from(bytes)).ok()) {
            return Ok(Found::Made(keep(s, of, place.clone(), Some(gids), Ok(Arc::new(live)))));
        }
    }
    Ok(Found::Build(open))
}

/// What is kept for the revision and the included files at `place`.
fn kept<'a>(s: &'a mut Session, now: &'a Now, place: &'a LivePlace) -> impl DoubleEndedIterator<Item = &'a Live> {
    s.slot_mut::<Slot>().lines.get_mut().live.iter().filter(move |l| l.doc == now.doc && l.state == now.state() && l.place == *place)
}

fn keep(s: &mut Session, (doc, state): (u64, (u64, u64)), place: LivePlace, gids: Option<BTreeSet<u16>>, made: Made) -> Made {
    let live = &mut s.slot_mut::<Slot>().lines.get_mut().live;
    // An older revision is not asked for again, but for an undo, which is as quick to make.
    live.retain(|l| l.doc != doc || l.state == state);
    while live.len() >= MAX_LIVE {
        live.pop_front();
    }
    live.push_back(Live { doc, state, place, gids, made: made.clone() });
    made
}

/// The kept build made at `at` that follows the document as it is now.
fn kept_base(s: &mut Session, now: &Now, at: &LivePlace) -> Option<Arc<Base>> {
    let bases = &mut s.slot_mut::<Slot>().lines.get_mut().bases;
    let follows = |k: &mut KeptBase| {
        if k.doc != now.doc || k.base.live.place() != at {
            return false;
        }
        if k.answer.0 != now.state() {
            k.answer = (now.state(), k.base.live.accepts(&now.font, &now.options, now.includes.included.as_ref()));
        }
        k.answer.1
    };
    let found = bases.iter_mut().rposition(follows)?;
    let kept = bases.remove(found)?;
    let base = Arc::clone(&kept.base);
    bases.push_back(kept);
    Some(base)
}
