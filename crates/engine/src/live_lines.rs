//! The shaper of lines of text in the font as it is now, at any place on its axes, after every edit without a new
//! build (row `textPreview.layout`; `docs/engine-api.md` › Lines of text).
//!
//! [`shaper`] keeps a few builds of the preview font ([`glyphcraft_compile::live::LiveBase`]) and brings the glyphs a
//! caller shows up to date in one of them: the build of the first master for every place where the font allows it, else
//! one of the place itself. An edit a build cannot follow (a new or renamed glyph, a changed feature, a removed
//! kerning pair) takes a new build. The builds last used stay, so undoing such an edit finds the build before it.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use glyphcraft_compile::live::{Included, LiveBase, LivePlace, one_base};
use glyphcraft_compile::{CompileError, Options};
use glyphcraft_model::{Font, Target};
use glyphcraft_textlayout::PreviewShaper;

use crate::cmd::preview_line::Place;
use crate::preview_shapers::{build_options, shaper_of};
use crate::{EngineError, Result, Session};

/// Builds kept: a row of weights has one each in a font whose code reads the axes.
const MAX_BASES: usize = 16;
/// Shapers of a few glyphs kept, and reasons why there is none.
const MAX_LIVE: usize = 16;
/// Most glyphs a kept shaper's are joined to, for the lines asked for one after the other.
const MAX_JOINED: usize = 4_000;

/// A shaper, or why the text is not shaped.
pub type Made = std::result::Result<Arc<PreviewShaper>, String>;

/// A build with its shapers.
struct Base {
    live: LiveBase,
    full: Arc<PreviewShaper>,
    /// Without `GPOS`: it finds the glyphs of a line.
    finder: Arc<PreviewShaper>,
}

struct KeptBase {
    doc: u64,
    base: Arc<Base>,
    /// The last revision asked about, and whether the build follows it.
    answer: (u64, bool),
}

/// What was made for some glyphs of a document's revision at a place.
struct Live {
    doc: u64,
    revision: u64,
    place: LivePlace,
    /// The glyphs it holds; `None`: every glyph.
    gids: Option<BTreeSet<u16>>,
    made: Made,
}

/// Newest last.
#[derive(Default)]
struct Slot {
    bases: VecDeque<KeptBase>,
    live: VecDeque<Live>,
    /// The files the code includes, as read for a revision of a document.
    included: Option<(u64, u64, Option<Included>)>,
    built: usize,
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
    /// The files the feature code includes; `None` when they cannot be told.
    included: Option<Included>,
}

/// The shaper of the active document at `place` for lines that show the glyphs `shown` finds with the shaper it is given,
/// which knows every glyph and substitution but no positions.
pub fn shaper(s: &mut Session, place: &Place, shown: &mut dyn FnMut(&PreviewShaper) -> Vec<u16>) -> Result<Made> {
    let options = build_options(s)?;
    let doc = s.doc()?;
    let (doc, revision, font) = (doc.id, doc.revision, Arc::clone(&doc.font));
    let included = included(s, (doc, revision), &font, &options);
    let now = Now { doc, revision, font, options, included };
    let place = match place {
        Place::Master(id) => LivePlace::Target(Target::Master(id.clone())),
        Place::Instance(i) => LivePlace::Target(Target::Instance(*i)),
        Place::Location(at) => LivePlace::Location(at.clone()),
    };
    if let Some(whole) = kept(s, &now, &place).find(|l| l.gids.is_none()) {
        return Ok(whole.made.clone());
    }
    let mut tries = vec![place.clone()];
    if let Some(first) = now.font.masters.first().map(|m| LivePlace::Target(Target::Master(m.id.clone())))
        && first != place
        && kept_base(s, &now, &first).map_or_else(|| one_base(&now.font, now.included.as_ref()), |b| b.live.serves(&now.font, &place))
    {
        tries.insert(0, first);
    }
    for at in tries {
        let base = match kept_base(s, &now, &at) {
            Some(base) => base,
            None => match build(s, &now, &at)? {
                Ok(base) => base,
                Err(_) if at != place => continue,
                Err(why) => return Ok(keep(s, &now, place, None, Err(why))),
            },
        };
        if at == place && base.live.is_of(&now.font) {
            return Ok(keep(s, &now, place, None, Ok(Arc::clone(&base.full))));
        }
        if !base.live.serves(&now.font, &place) {
            continue;
        }
        let asked: BTreeSet<u16> = shown(&base.finder).into_iter().collect();
        let held = |l: &&Live| l.gids.as_ref().is_some_and(|gids| asked.is_subset(gids));
        if let Some(live) = kept(s, &now, &place).find(held) {
            return Ok(live.made.clone());
        }
        // The next line of a window mostly shows glyphs of the one before it.
        let before = kept(s, &now, &place).filter_map(|l| l.gids.as_ref()).next_back();
        let gids = match before {
            Some(before) if before.len().saturating_add(asked.len()) <= MAX_JOINED => before.union(&asked).copied().collect(),
            _ => asked,
        };
        let list: Vec<u16> = gids.iter().copied().collect();
        let bytes = match base.live.font_for(&now.font, &place, &list) {
            Ok(bytes) => bytes,
            Err(CompileError::Cancelled) => return Err(EngineError::Cancelled),
            // The build of the place says what is wrong.
            Err(_) => None,
        };
        crate::work::check()?;
        if let Some(live) = bytes.and_then(|bytes| base.full.with_bytes(Arc::from(bytes)).ok()) {
            return Ok(keep(s, &now, place, Some(gids), Ok(Arc::new(live))));
        }
    }
    let made = build(s, &now, &place)?.map(|base| Arc::clone(&base.full));
    Ok(keep(s, &now, place, None, made))
}

/// The files the feature code includes, read once per revision.
fn included(s: &mut Session, (doc, revision): (u64, u64), font: &Font, options: &Options) -> Option<Included> {
    if let Some((d, r, read)) = &s.slot_mut::<Slot>().included
        && (*d, *r) == (doc, revision)
    {
        return read.clone();
    }
    let read = crate::cmd::features_compile::included(font, options.feature_dir.as_deref());
    s.slot_mut::<Slot>().included = Some((doc, revision, read.clone()));
    read
}

/// What is kept for the revision at `place`.
fn kept<'a>(s: &'a mut Session, now: &'a Now, place: &'a LivePlace) -> impl DoubleEndedIterator<Item = &'a Live> {
    s.slot_mut::<Slot>().live.iter().filter(move |l| l.doc == now.doc && l.revision == now.revision && l.place == *place)
}

fn keep(s: &mut Session, now: &Now, place: LivePlace, gids: Option<BTreeSet<u16>>, made: Made) -> Made {
    let live = &mut s.slot_mut::<Slot>().live;
    // An older revision is not asked for again, but for an undo, which is as quick to make.
    live.retain(|l| l.doc != now.doc || l.revision == now.revision);
    while live.len() >= MAX_LIVE {
        live.pop_front();
    }
    live.push_back(Live { doc: now.doc, revision: now.revision, place, gids, made: made.clone() });
    made
}

/// The kept build made at `at` that follows the document as it is now.
fn kept_base(s: &mut Session, now: &Now, at: &LivePlace) -> Option<Arc<Base>> {
    let bases = &mut s.slot_mut::<Slot>().bases;
    let follows = |k: &mut KeptBase| {
        if k.doc != now.doc || k.base.live.place() != at {
            return false;
        }
        if k.answer.0 != now.revision {
            k.answer = (now.revision, k.base.live.accepts(&now.font, &now.options, now.included.as_ref()));
        }
        k.answer.1
    };
    let found = bases.iter_mut().rposition(follows)?;
    let kept = bases.remove(found)?;
    let base = Arc::clone(&kept.base);
    bases.push_back(kept);
    Some(base)
}

/// Builds the font at `at` and keeps the build.
fn build(s: &mut Session, now: &Now, at: &LivePlace) -> Result<std::result::Result<Arc<Base>, String>> {
    s.slot_mut::<Slot>().built += 1;
    let live = match LiveBase::build(&now.font, at, &now.options, now.included.clone()) {
        Ok(live) => live,
        Err(CompileError::Cancelled) => return Err(EngineError::Cancelled),
        Err(e) => return Ok(Err(e.to_string())),
    };
    // A stopped build says nothing of the document.
    crate::work::check()?;
    let made = shaper_of(live.full()).and_then(|full| Ok((full, shaper_of(live.gsub_only())?)));
    let (full, finder) = match made {
        Ok(shapers) => shapers,
        Err(why) => return Ok(Err(why)),
    };
    let base = Arc::new(Base { live, full, finder });
    let bases = &mut s.slot_mut::<Slot>().bases;
    while bases.len() >= MAX_BASES {
        bases.pop_front();
    }
    bases.push_back(KeptBase { doc: now.doc, base: Arc::clone(&base), answer: (now.revision, true) });
    Ok(Ok(base))
}
