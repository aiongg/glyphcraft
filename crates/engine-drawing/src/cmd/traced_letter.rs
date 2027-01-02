//! One letter traced from the scan behind it, for `glyph.autotraceImage` and for the window Trace Image, which shows the outline
//! before the command puts it into the font.
//!
//! | From | How |
//! |---|---|
//! | the image | what of it shows, through its mask and with its adjustments ([`scan_view`]) |
//! | the average of all prints of the letter | the pages Trace Pages keeps the work on ([`kept_pages`]) are read again, as they were left there |
//!
//! Reading pages takes long and tracing does not, so a [`Bench`] holds what was read and drawn. The numbers are units of the font
//! either way.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

pub use glyphcraft_color::AssetStore;
use glyphcraft_geom::{Affine, Point, Vec2};
use glyphcraft_imagery::MAX_PIXELS;
use glyphcraft_model::{At, Font, Glyph, Image, Layer, Metrics, OutlineNumbers, OwnOutline, PageOf, PageWork, Path, Traced, metric, plain_path};
use glyphcraft_pathops::contours_from_bez;
use glyphcraft_pathops::trace::{self, TraceOptions};
use glyphcraft_scan::adjust::Step;
use glyphcraft_scan::drawn::{self, Choice};
use glyphcraft_scan::outline::{self, Scale, Settings, Stem};
use glyphcraft_scan::reading::{Place, Reading, TYPE_PER_X};
use glyphcraft_scan::{Kind, Picture, forms};
use serde_json::{Map, Value};

use super::add_traced::LIGATURES;
use super::autotrace::{ID, TRACE_SMOOTHNESS, TRACE_THRESHOLD, to_path};
use super::common::{grid, master_metrics};
use super::trace_pages::{self, Given, kept_numbers, numbers_of};
use crate::Result;
use crate::compare_fonts;
use crate::kept_pages::{self, KeptPage};
use crate::page_work;
use crate::params::Params;
use crate::scan_view::{self, Pages, Unread};

/// The type of an image is taken to be at most this many times its height: an image drawn small in the glyph is traced
/// by its own size.
const MOST_TYPE_PER_HEIGHT: f64 = 1.5;
/// Two places on a page, as shares of it, that are nearer than this are the same one.
const SAME_PLACE: f64 = 1e-5;
/// The same in pixels of the scan.
const SAME_PIXEL: f64 = 1.0;
/// Most bytes of the pictures a [`Bench`] holds.
const MOST_HELD: usize = 256 << 20;
/// How often a wait for pages looks whether it is still wanted.
const WAIT: Duration = Duration::from_millis(20);
/// Ink from which on a pixel counts for the middle of a letter.
const INKED: u8 = 128;

// ── what is asked for ───────────────────────────────────────────────────────────────────────────

/// What the caller says of the outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    options: TraceOptions,
    given: Given,
    /// From the average of the prints, or from the image; `None` is the average where the letter was made from one, if `kept`.
    average: Option<bool>,
    /// What is not given is as Trace Pages has it for the letter.
    kept: bool,
}

impl Wanted {
    pub fn read(p: &Params, value: &Value) -> Result<Wanted> {
        let options = TraceOptions {
            threshold: p.opt_f64("threshold")?.unwrap_or(TRACE_THRESHOLD),
            smoothness: p.opt_f64("smoothness")?.unwrap_or(TRACE_SMOOTHNESS),
            speck: p.opt_f64("speck")?.unwrap_or(trace::DEFAULT_SPECK),
        };
        options.validate().map_err(|e| p.bad(e.to_string()))?;
        let average = match p.opt_str("from")? {
            None => None,
            Some("average") => Some(true),
            Some("image") => Some(false),
            Some(other) => return Err(p.bad(format!("`from` is \"image\" or \"average\", not \"{other}\""))),
        };
        let given = trace_pages::given(p, value.as_object().unwrap_or(&Map::new()))?;
        Ok(Wanted { options, given, average, kept: p.bool_or("keptNumbers", false)? })
    }

    /// Whether the numbers are those of Trace Pages, which the font keeps with the page.
    fn is_kept(&self) -> bool {
        let Given { tolerance, corners, offset, upright, level, .. } = self.given;
        self.kept || [tolerance, corners, offset, upright, level].iter().any(Option::is_some)
    }
}

/// Why a letter gives no outline, with the words for it.
#[derive(Clone, Debug)]
pub enum Untraced {
    /// The file is missing, or is no image that can be read.
    Unreadable(String),
    /// Nothing is darker than the threshold.
    Empty,
    /// The image or its outline is past a limit.
    TooDetailed(String),
}

impl Untraced {
    pub fn key(&self) -> &'static str {
        match self {
            Untraced::Unreadable(_) => "unreadable",
            Untraced::Empty => "empty",
            Untraced::TooDetailed(_) => "tooDetailed",
        }
    }

    pub fn message(self) -> String {
        match self {
            Untraced::Unreadable(why) | Untraced::TooDetailed(why) => why,
            Untraced::Empty => "the image has nothing darker than the threshold".into(),
        }
    }
}

impl From<Unread> for Untraced {
    fn from(why: Unread) -> Untraced {
        match why {
            Unread::Unreadable(why) => Untraced::Unreadable(why),
            Unread::TooLarge(why) => Untraced::TooDetailed(why),
        }
    }
}

type Tried<T> = std::result::Result<T, Untraced>;

fn unreadable(why: impl ToString) -> Untraced {
    Untraced::Unreadable(why.to_string())
}

fn detailed(why: impl ToString) -> Untraced {
    Untraced::TooDetailed(why.to_string())
}

// ── what it is traced from ──────────────────────────────────────────────────────────────────────

/// What the letters are traced from.
pub struct Source<'a> {
    pub font: &'a Font,
    pub store: &'a dyn AssetStore,
    pub bench: &'a Bench,
}

/// What was read and drawn so far. It is asked again and again while somebody tries numbers.
#[derive(Default)]
pub struct Bench {
    pages: Pages,
    read: Mutex<Option<Arc<Read>>>,
    /// By glyph, layer, and whether it is the average.
    letters: Mutex<HashMap<(String, String, bool), Held>>,
}

/// The [`Bench`] of a window, kept with the document while the command runs.
pub struct Shared(pub Arc<Bench>);

struct Held {
    basis: Basis,
    inked: Arc<Inked>,
    last: Option<(Settings, Arc<(Vec<Path>, Vec<Stem>)>)>,
}

/// All a picture depends on.
#[derive(Clone, PartialEq)]
struct Basis {
    image: Image,
    steps: Vec<Step>,
    cap_height: f64,
    grid: f64,
    /// Of an average: the page and the place of the letter.
    page: Option<(ReadAs, Option<At>)>,
}

/// A page with the work on it, compared only by what it is read with.
#[derive(Clone)]
struct ReadAs(KeptPage);

impl PartialEq for ReadAs {
    fn eq(&self, other: &ReadAs) -> bool {
        let (a, b): (&PageWork, &PageWork) = (&self.0.work, &other.0.work);
        self.0.is_same(&other.0)
            && self.0.set == other.0.set
            && (Arc::ptr_eq(&self.0.work, &other.0.work)
                || (a.kind, &a.script, &a.sum, a.angle, a.invert) == (b.kind, &b.script, &b.sum, b.angle, b.invert)
                    && (a.threshold, a.smallest_dot) == (b.threshold, b.smallest_dot)
                    && (&a.lines, &a.changes, &a.letters) == (&b.lines, &b.changes, &b.letters))
    }
}

/// The ink of a letter and how it lies in the font.
struct Inked {
    picture: Picture,
    scale: Scale,
    /// From the outline of `scale` to the font.
    to_font: Affine,
    /// The area of a pixel of the scan, in square units.
    pixel: f64,
    /// How many prints it is the average of.
    prints: Option<usize>,
    /// The name of the letter on its page, where the page was read.
    name: Option<String>,
}

/// Pages that were read again.
struct Read {
    master: String,
    /// With their numbers in the reading, none for an empty one, and the size of a pixel in units of the file.
    pages: Vec<(ReadAs, Option<usize>, f64)>,
    reading: Reading,
}

fn hold<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a letter is on a page whose work the font keeps.
struct OnPage {
    page: KeptPage,
    at: Option<At>,
    /// What it is called there, as far as that can be told without reading the page.
    name: Option<String>,
    /// The glyph was made from the average of all prints.
    averaged: bool,
}

/// The names a letter of a page can have that became `glyph`.
fn names_of(font: &Font, glyph: &Glyph) -> Vec<String> {
    let letters = |glyph: &Glyph| -> Vec<String> { glyph.unicodes.iter().filter_map(|code| char::from_u32(*code)).map(String::from).collect() };
    let mut out = letters(glyph);
    out.extend(LIGATURES.iter().filter(|(_, code)| glyph.unicodes.contains(code)).map(|(text, _)| (*text).to_owned()));
    let (base, form) = forms::parted(&glyph.name);
    if !form.is_empty()
        && let Some(base) = font.glyph(base)
    {
        out.extend(letters(base).into_iter().map(|letter| format!("{letter}{form}")));
    }
    if out.is_empty() && glyph.name.contains('_') {
        let parts = glyph.name.split('_').map(|part| letters(font.glyph(part)?).into_iter().next());
        out.extend(parts.collect::<Option<String>>());
    }
    out
}

/// Whether a letter called `name` can be on the page.
fn mentions(work: &PageWork, name: &str) -> bool {
    let small = forms::parted(name).0;
    let large = small.to_uppercase();
    let has = |text: &String| text.contains(small) || text.contains(&large);
    work.lines.iter().flat_map(|line| [&line.typed, &line.read]).flatten().any(has)
        || work.changes.iter().filter_map(|one| one.name.as_ref()).any(has)
        || work.letters.iter().any(|one| one.name == name)
}

fn is_near(a: At, b: At) -> bool {
    (a.x - b.x).abs() < SAME_PLACE && (a.y - b.y).abs() < SAME_PLACE
}

fn on_page(font: &Font, glyph: &Glyph, image: &Image) -> Option<OnPage> {
    let (page, at) = kept_pages::of_image(font, image)?;
    let names = names_of(font, glyph);
    let work = &page.work;
    let here = |one: &At| at.is_some_and(|at| is_near(*one, at));
    let (name, averaged) = if let Some(own) = work.letters.iter().find(|one| names.contains(&one.name)) {
        (Some(own.name.clone()), own.average)
    } else if let Some(other) = work.letters.iter().find(|one| one.examples.iter().any(here)) {
        // An alternate: a print that was chosen beside the average.
        (Some(other.name.clone()), false)
    } else {
        // What is not in the list was taken as at the start: of print, the average.
        (names.iter().find(|name| mentions(work, name)).or(names.first()).cloned(), true)
    };
    let averaged = averaged && at.is_some() && page_work::kind_of(work) == Kind::Print;
    Some(OnPage { page, at, name, averaged })
}

/// The layer whose image is traced into `layer`: the one `named`, else its own or the one behind it.
pub fn picture_of<'g>(glyph: &'g Glyph, layer: &'g Layer, named: Option<&str>) -> Option<&'g Layer> {
    let named = named.and_then(|id| glyph.layers.iter().find(|layer| layer.id == id && layer.info.image.is_some()));
    named.or_else(|| glyph.picture_layer(layer))
}

/// The height of the capitals of a master, which is the size of the type an image is traced as.
fn cap_height(font: &Font, master: &str) -> f64 {
    let value = font.masters.iter().find(|m| m.id == master).and_then(|m| {
        let definition = font.metrics.iter().find(|d| d.is_plain(metric::CAP_HEIGHT))?;
        m.metric_values.on(definition.id).map(|v| v.pos)
    });
    value.unwrap_or_else(|| Metrics::defaults(font.source.format, font.units_per_em).cap_height)
}

impl Inked {
    /// What of `image` shows, of a layer of `master`.
    fn of_image(source: &Source<'_>, image: &Image, master: &str) -> Tried<Inked> {
        let file = image.path.as_deref().ok_or_else(|| unreadable("the image names no file"))?;
        let opened = source.bench.pages.open(source.store, &source.store.on_layer(master, file), image.page.unwrap_or(1))?;
        let look = scan_view::look(source.font, image, opened.scan.size(), opened.unit).map_err(unreadable)?;
        let (part, by) = look.part(&opened.scan, f64::MAX).map_err(unreadable)?;
        let picture = part.ink().map_err(unreadable)?;
        let place = scan_view::placed(image.transform, part.area, by, opened.scan.size().1, opened.unit).affine();
        let per_pixel = place.determinant().abs().sqrt();
        let high = f64::from(picture.height());
        let type_px = if per_pixel > 0.0 { cap_height(source.font, master).abs() / per_pixel } else { high };
        let type_px = type_px.min(MOST_TYPE_PER_HEIGHT * high).clamp(2.0, 1e5);
        if !(per_pixel > 0.0) {
            return Err(unreadable("it is placed so that nothing of it can be seen"));
        }
        Ok(Inked {
            picture,
            scale: Scale { type_px, type_units: type_px * per_pixel, origin: Point::ZERO },
            to_font: place * Affine::scale(per_pixel.recip()),
            pixel: (per_pixel / by).powi(2),
            prints: None,
            name: None,
        })
    }

    /// The average of the prints of the letter at a place of `page`, where `image` shows it.
    fn average(source: &Source<'_>, image: &Image, master: &str, on: &OnPage) -> Tried<Inked> {
        let cancel: &dyn Fn() -> bool = &crate::work::cancelled;
        let read = source.bench.read(source, master, &on.page, on.name.as_deref())?;
        let reading = &read.reading;
        let lost = || unreadable("the letter is not found on its page any more");
        let here = ReadAs(on.page.clone());
        let (scan, unit) = read.pages.iter().find(|(page, ..)| *page == here).and_then(|(_, scan, unit)| Some(((*scan)?, *unit))).ok_or_else(lost)?;
        let (Some(size), Some(page), Some(at)) = (reading.size(scan), reading.page(scan), on.at) else { return Err(lost()) };
        let (lines, at) = (reading.lines(scan), page.from_scan(page_work::place(at, size)));
        let bounds = |place: &Place| lines.get(place.1).and_then(|line| line.letters.get(place.2)).map(|letter| letter.bounds);
        let examples = reading.examples();
        let holds = |place: &&Place| place.0 == scan && bounds(place).is_some_and(|bounds| bounds.contains(at));
        let mut found: Vec<(&String, Place)> = examples.iter().filter_map(|(name, all)| Some((name, *all.iter().find(holds)?))).collect();
        // Boxes of neighbours can lie over each other.
        found.sort_by_key(|(name, _)| on.name.as_ref() != Some(*name));
        let (name, place) = found.into_iter().next().ok_or_else(lost)?;
        let pivot = bounds(&place).map(|bounds| page.to_scan(bounds.center())).ok_or_else(lost)?;
        let prints = drawn::prints(reading, name).len();
        let choice = Choice { name: name.clone(), average: true, examples: Vec::new() };
        let drawn = drawn::draw(reading, &choice, None, &[], cancel).map_err(unreadable)?.into_iter().next().ok_or_else(lost)?;
        // The average lies over its best print. When the image shows another one, it goes where that one stands.
        let best = drawn.behind.as_ref().filter(|best| best.scan == scan && (best.pivot - pivot).hypot() < SAME_PIXEL);
        let (from_scan, anchor, type_px) = match best {
            Some(best) => (best.place, drawn.anchor, drawn.type_px),
            None => {
                let cut = reading.cut(place, reading.x_height().clamp(40.0, 400.0)).map_err(unreadable)?;
                let behind = reading.behind(place, &cut, cancel).map_err(unreadable)?;
                (behind.place, cut.anchor, cut.type_px)
            }
        };
        // Of a letter one unit high: the units of a pixel of the scan, and the place of its lower left corner.
        let high = f64::from(size.1);
        let per_pixel = from_scan.determinant().abs().sqrt() / type_px;
        let corner = (from_scan * Point::new(0.0, high) - anchor) / type_px;
        if !(per_pixel.is_finite() && per_pixel > 0.0) {
            return Err(lost());
        }
        let of_scan =
            image.path.as_deref().is_some_and(|path| plain_path(path) == plain_path(&on.page.file)) && image.page.unwrap_or(1) == on.page.page;
        let (to_font, pixel) = if of_scan {
            let look = scan_view::look(source.font, image, size, unit).map_err(unreadable)?;
            let to_letter = Affine::new([per_pixel, 0.0, 0.0, -per_pixel, corner.x, corner.y + per_pixel * high]);
            (look.to_font * to_letter.inverse(), look.to_font.determinant().abs())
        } else {
            // The image is a finished picture of the letter, pixel for pixel: the middles of the ink lie over each other.
            let shown = Inked::of_image(source, image, master)?;
            let units = shown.pixel.sqrt() / per_pixel;
            let middle = |inked: &Picture| middle_of(inked).ok_or(Untraced::Empty);
            let to = shown.to_font * (middle(&shown.picture)? * (shown.scale.type_units / shown.scale.type_px)).to_point();
            let from = (middle(&drawn.picture)? - drawn.anchor.to_vec2()) / drawn.type_px * units;
            (Affine::translate(to.to_vec2() - from) * Affine::scale(units), shown.pixel)
        };
        let type_units = to_font.determinant().abs().sqrt();
        if !(type_units.is_finite() && type_units > 0.0) {
            return Err(unreadable("it is placed so that nothing of it can be seen"));
        }
        Ok(Inked {
            picture: drawn.picture,
            scale: Scale { type_px: drawn.type_px, type_units, origin: drawn.anchor },
            to_font: to_font * Affine::scale(type_units.recip()),
            pixel,
            prints: Some(prints),
            name: Some(name.clone()),
        })
    }

    fn trace(&self, settings: &Settings, step: f64) -> Tried<(Vec<Path>, Vec<Stem>)> {
        let traced = outline::trace(&self.picture, &self.scale, settings, &crate::work::cancelled).map_err(detailed)?;
        // A mirroring transform turns every contour round; turn them back.
        let mirrored = self.to_font.determinant() < 0.0;
        let mut out = Vec::new();
        for bez in traced.paths {
            for contour in contours_from_bez(&(self.to_font * bez)) {
                let contour = if mirrored { contour.reversed().map_err(detailed)? } else { contour };
                if let Some(path) = to_path(&contour, step).map_err(detailed)? {
                    out.push(path);
                }
            }
        }
        Ok((out, traced.stems))
    }
}

/// The middle of the ink, in pixels from the bottom left.
fn middle_of(picture: &Picture) -> Option<Vec2> {
    let (mut across, mut down): (Option<(usize, usize)>, Option<(usize, usize)>) = (None, None);
    let wider = |now: Option<(usize, usize)>, from: usize, to: usize| Some(now.map_or((from, to), |(a, b)| (a.min(from), b.max(to))));
    for (y, row) in picture.ink().chunks((picture.width() as usize).max(1)).enumerate() {
        let inked = |v: &u8| *v >= INKED;
        if let (Some(from), Some(to)) = (row.iter().position(inked), row.iter().rposition(inked)) {
            (across, down) = (wider(across, from, to + 1), wider(down, y, y + 1));
        }
    }
    let ((x0, x1), (y0, y1)) = (across?, down?);
    Some(Vec2::new((x0 + x1) as f64 / 2.0, f64::from(picture.height()) - (y0 + y1) as f64 / 2.0))
}

/// The name of a file without its folders.
fn called(file: &str) -> &str {
    plain_path(file).rsplit(['/', '\\']).next().unwrap_or_default()
}

impl Bench {
    /// The pages that were read. Another thread can be reading them at the moment: a cancel ends the wait.
    fn held(&self) -> Tried<MutexGuard<'_, Option<Arc<Read>>>> {
        loop {
            match self.read.try_lock() {
                Ok(held) => return Ok(held),
                Err(TryLockError::Poisoned(held)) => return Ok(held.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    crate::work::check().map_err(unreadable)?;
                    std::thread::sleep(WAIT);
                }
            }
        }
    }

    /// Reads `page` and the pages it was read together with, as far as a letter called `name` can be on them.
    fn read(&self, source: &Source<'_>, master: &str, page: &KeptPage, name: Option<&str>) -> Tried<Arc<Read>> {
        let kind = page_work::kind_of(&page.work);
        let beside = |one: &KeptPage| {
            page.set.is_some() && one.set == page.set && page_work::kind_of(&one.work) == kind && name.is_none_or(|name| mentions(&one.work, name))
        };
        let every: Vec<ReadAs> = kept_pages::all(source.font).into_iter().map(|(one, _)| ReadAs(one)).collect();
        let needed = |one: &ReadAs| one.0.is_same(page) || beside(&one.0);
        let mut held = self.held()?;
        let has = |read: &Read, one: &ReadAs| read.pages.iter().any(|(own, ..)| own == one);
        let before = held.as_ref().filter(|read| read.master == master);
        if let Some(read) = before.filter(|read| every.iter().filter(|one| needed(one)).all(|one| has(read, one))) {
            return Ok(Arc::clone(read));
        }
        // The pages of the same book that were read for other letters stay, for the next one.
        let stays = |one: &ReadAs| page.set.is_some() && one.0.set == page.set && before.is_some_and(|read| has(read, one));
        let mut all: Vec<(ReadAs, Arc<[u8]>)> = Vec::new();
        for one in every.iter().filter(|one| needed(one) || stays(one)) {
            // A file that is missing is told of before any page is read.
            let file = &one.0.file;
            let bytes = source.store.read(&source.store.on_layer(master, file)).map_err(|e| unreadable(format!("{}: {e}", called(file))))?;
            all.push((one.clone(), bytes));
        }
        all.sort_by(|(ReadAs(a), _), (ReadAs(b), _)| (&a.file, a.page).cmp(&(&b.file, b.page)));
        // Two books do not fit into memory side by side.
        *held = None;
        let cancel: &dyn Fn() -> bool = &crate::work::cancelled;
        let mut reading = Reading::new(kind);
        let script = page_work::script_of(&page.work.script).unwrap_or(glyphcraft_scan::scripts::Script::Latin);
        // Only lines nobody named and no letter of was kept are compared with anything.
        compare_fonts::hand_to(&mut reading, compare_fonts::of_font(source.font, master, script).iter());
        if let Some((x_height, capitals)) = compare_fonts::heights(source.font, master) {
            reading.for_font(x_height, capitals);
        }
        let mut pages = Vec::with_capacity(all.len());
        for (one, bytes) in all {
            let ReadAs(KeptPage { file, page: number, work, .. }) = &one;
            let lost = |why: String| Untraced::Unreadable(format!("{}: {why}", called(file)));
            let decoded = super::image::decode_page(&bytes, *number, MAX_PIXELS).map_err(lost)?;
            let picture = trace_pages::ink_of(&decoded.image).map_err(lost)?;
            let size = (picture.width(), picture.height());
            let (page, ink) = page_work::settings(work, size);
            let scan = match reading.add_called(picture, None, page, ink, cancel) {
                Ok(scan) => {
                    reading.restore(scan, &page_work::before(work, size), cancel).map_err(|e| lost(e.to_string()))?;
                    Some(scan)
                }
                Err(glyphcraft_scan::Error::NoText) => None,
                Err(e) => return Err(lost(e.to_string())),
            };
            pages.push((one, scan, decoded.units_per_pixel));
        }
        // A page that was read later can have given the letters of an earlier one other names.
        for (ReadAs(page), scan, _) in &pages {
            if let Some((scan, size)) = scan.and_then(|scan| Some((scan, reading.size(scan)?))) {
                reading.name_as(scan, &page_work::before(&page.work, size), cancel);
            }
        }
        crate::work::check().map_err(unreadable)?;
        let read = Arc::new(Read { master: master.to_owned(), pages, reading });
        *held = Some(Arc::clone(&read));
        Ok(read)
    }

    fn inked(&self, key: &(String, String, bool), basis: Basis, make: impl FnOnce() -> Tried<Inked>) -> Tried<Arc<Inked>> {
        if let Some(held) = hold(&self.letters).get(key).filter(|held| held.basis == basis) {
            return Ok(Arc::clone(&held.inked));
        }
        let inked = Arc::new(make()?);
        let mut letters = hold(&self.letters);
        let size = |inked: &Inked| inked.picture.ink().len();
        if letters.values().map(|held| size(&held.inked)).sum::<usize>() + size(&inked) > MOST_HELD {
            letters.clear();
        }
        letters.insert(key.clone(), Held { basis, inked: Arc::clone(&inked), last: None });
        Ok(inked)
    }
}

// ── the outline ─────────────────────────────────────────────────────────────────────────────────

/// What the font keeps of it, with the work on its page.
#[derive(Clone, Debug)]
pub struct Own {
    page: PageOf,
    set: Option<String>,
    name: String,
    /// The print; `None` is the average.
    example: Option<At>,
    numbers: OutlineNumbers,
}

#[derive(Clone, Debug)]
pub struct Found {
    /// Closed paths in the units of the glyph, on the grid.
    pub paths: Vec<Path>,
    /// The layer whose image it was.
    pub picture: String,
    pub own: Option<Own>,
    /// How many prints it is the average of.
    pub prints: Option<usize>,
    /// The straight stems as they are in the scan.
    pub stems: Vec<Stem>,
}

/// What a letter was traced with, and what came of it.
pub struct Answer {
    /// The glyph was made from the average of all prints, so that it can be again.
    pub averaged: bool,
    /// This outline is from the average.
    pub average: bool,
    /// The numbers it was traced with.
    pub numbers: Settings,
    pub found: Tried<Found>,
}

/// What is known of a letter before anything of it is read.
pub struct Known {
    on: Option<OnPage>,
    /// As in [`Answer`].
    pub averaged: bool,
    average: bool,
    pub numbers: Settings,
    /// The tolerance that goes without saying.
    usual: f64,
}

fn known(font: &Font, glyph: &Glyph, layer: &Layer, image: &Image, wanted: &Wanted) -> Known {
    let on = on_page(font, glyph, image);
    let averaged = on.as_ref().is_some_and(|on| on.averaged);
    let average = wanted.average.unwrap_or(wanted.kept && averaged);
    // The numbers Trace Pages has for it.
    let kept = on.as_ref().map(|on| kept_for(on, average)).filter(|_| wanted.kept);
    let mut numbers = wanted.given.over(kept.map_or_else(Settings::default, |kept| numbers_of(&kept).0));
    let set = on.as_ref().and_then(|on| on.page.work.outlines.x_height).filter(|height| trace_pages::X_HEIGHT.contains(height));
    let x_height = set.or_else(|| Some(master_metrics(font, font.master(&layer.master).ok()?).x_height)).filter(|height| *height >= 1.0);
    let usual = (outline::TOLERANCE_SHARE * TYPE_PER_X * x_height.unwrap_or(500.0)).round().max(1.0);
    let smoothness = wanted.options.smoothness;
    if wanted.kept {
        numbers.tolerance = numbers.tolerance.or(Some(usual));
    } else if wanted.given.corners.is_none() {
        // Smoothness 0.25, the default, is the outline tracing's own tolerance and corner angle.
        numbers.corners = outline::DEFAULT_CORNERS + 40.0 * (smoothness - trace::DEFAULT_SMOOTHNESS);
    }
    numbers.threshold = wanted.options.threshold;
    Known { on, averaged, average, numbers, usual }
}

/// Traces the image of `picture` for `layer` of `glyph`.
pub fn trace(source: &Source<'_>, glyph: &Glyph, layer: &Layer, picture: &Layer, wanted: &Wanted) -> Answer {
    let Some(image) = picture.info.image.as_ref() else {
        let found = Err(unreadable("the layer has no image"));
        return Answer { averaged: false, average: false, numbers: Settings::default(), found };
    };
    let font = source.font;
    let Known { on, averaged, average, numbers, usual } = known(font, glyph, layer, image, wanted);
    let smoothness = wanted.options.smoothness;

    let found = || -> Tried<Found> {
        if average && on.is_none() {
            return Err(unreadable("the font keeps no work of Trace Pages on its page"));
        }
        if average && !averaged {
            return Err(unreadable("it was not made from the average of several prints"));
        }
        let basis = Basis {
            image: image.clone(),
            steps: scan_view::steps(font, image),
            cap_height: cap_height(font, &layer.master),
            grid: grid(font),
            page: on.as_ref().filter(|_| average).map(|on| (ReadAs(on.page.clone()), on.at)),
        };
        let key = (glyph.name.clone(), layer.id.clone(), average);
        let step = basis.grid;
        let inked = source.bench.inked(&key, basis, || match on.as_ref().filter(|_| average) {
            Some(on) => Inked::average(source, image, &layer.master, on),
            None => Inked::of_image(source, image, &layer.master),
        })?;
        // Reading a large picture takes a while, and tracing it a while more.
        crate::work::check().map_err(unreadable)?;
        let mut settings = numbers;
        settings.speck = Some(wanted.options.speck * inked.pixel);
        if settings.tolerance.is_none() && smoothness != trace::DEFAULT_SMOOTHNESS {
            let per_pixel = inked.scale.type_units / inked.scale.type_px;
            settings.tolerance = Some((outline::TOLERANCE_SHARE * inked.scale.type_px).max(0.45) * (0.5 + 2.0 * smoothness) * per_pixel);
        }
        let before = hold(&source.bench.letters).get(&key).and_then(|held| held.last.clone()).filter(|(with, _)| *with == settings);
        let traced = match before {
            Some((_, traced)) => traced,
            None => {
                let traced = Arc::new(inked.trace(&settings, step)?);
                if let Some(held) = hold(&source.bench.letters).get_mut(&key).filter(|held| Arc::ptr_eq(&held.inked, &inked)) {
                    held.last = Some((settings, Arc::clone(&traced)));
                }
                traced
            }
        };
        let (paths, stems) = (traced.0.clone(), traced.1.clone());
        if paths.is_empty() {
            return Err(Untraced::Empty);
        }
        let own = on.as_ref().filter(|_| wanted.is_kept()).and_then(|on| {
            let tidied = kept_for(on, average).tidy.map_or(glyphcraft_scan::tidy::DEFAULT_AMOUNT, |percent| percent / 100.0);
            let asked = Settings { tolerance: numbers.tolerance.filter(|tolerance| *tolerance != usual), ..numbers };
            Some(Own {
                page: (plain_path(&on.page.file).to_owned(), on.page.page),
                set: on.page.set.clone(),
                name: inked.name.clone().or_else(|| on.name.clone())?,
                example: if average { None } else { Some(example_of(on)?) },
                numbers: kept_numbers(&asked, tidied),
            })
        });
        Ok(Found { paths, picture: picture.id.clone(), own, prints: inked.prints, stems })
    };
    let found = found();
    Answer { averaged, average, numbers, found }
}

/// The place of the print, as the work on the page names it.
fn example_of(on: &OnPage) -> Option<At> {
    let at = on.at?;
    let own = on.page.work.outlines.own.iter().filter_map(|own| own.example);
    let chosen = on.page.work.letters.iter().flat_map(|one| one.examples.iter().copied());
    Some(own.chain(chosen).find(|one| is_near(*one, at)).unwrap_or(at))
}

fn is_of(own: &OwnOutline, name: &str, example: Option<At>) -> bool {
    own.name == name
        && match (own.example, example) {
            (None, None) => true,
            (Some(one), Some(other)) => is_near(one, other),
            _ => false,
        }
}

/// The numbers Trace Pages has for the drawing: its own, or those of all letters.
fn kept_for(on: &OnPage, average: bool) -> OutlineNumbers {
    let outlines = &on.page.work.outlines;
    let of = |example: Option<At>| {
        let name = on.name.as_deref()?;
        outlines.own.iter().find(|own| is_of(own, name, example))?.numbers
    };
    on.at.filter(|_| !average).and_then(|at| of(Some(at))).or_else(|| of(None)).unwrap_or(outlines.all)
}

/// What a window asks of the letter `glyph`: `params` are those of the command.
fn asked<'f>(font: &'f Font, params: &Value, glyph: &str) -> Result<(Wanted, &'f Glyph, &'f Layer, &'f Layer)> {
    let p = Params::new(ID, params)?;
    let wanted = Wanted::read(&p, params)?;
    let (glyph, layer) = font
        .glyph(glyph)
        .and_then(|own| Some((own, own.layers.iter().find(|layer| Some(&*layer.id) == p.opt_str("layer").ok().flatten())?)))
        .ok_or_else(|| p.bad(format!("no glyph `{glyph}` with this layer")))?;
    let picture = picture_of(glyph, layer, p.opt_str("picture")?).unwrap_or(layer);
    Ok((wanted, glyph, layer, picture))
}

/// What a window shows of the letter until [`beside`] has the outline; `None` for one without an image.
pub fn before(font: &Font, params: &Value, glyph: &str) -> Option<Known> {
    let (wanted, glyph, layer, picture) = asked(font, params, glyph).ok()?;
    Some(known(font, glyph, layer, picture.info.image.as_ref()?, &wanted))
}

/// The outline for a window.
pub fn beside(source: &Source<'_>, params: &Value, glyph: &str) -> Result<Answer> {
    let (wanted, glyph, layer, picture) = asked(source.font, params, glyph)?;
    let answer = trace(source, glyph, layer, picture, &wanted);
    crate::work::check()?;
    Ok(answer)
}

/// Keeps the numbers of letters that were traced in the place of their drawings with the work on their pages, where Trace Pages
/// finds them as the letter's own. An outline drawn there by hand goes.
pub(super) fn keep(font: &mut Font, all: &[Own]) {
    if all.is_empty() {
        return;
    }
    let mut pages: HashMap<PageOf, Traced> = font.traced();
    let mut changed = false;
    for own in all {
        for (at, page) in &mut pages {
            let here = *at == own.page;
            // The average of a letter is that of all pages read together.
            let beside = own.example.is_none() && own.set.is_some() && page.set == own.set;
            let Some(work) = page.work.as_mut().filter(|_| here || beside) else { continue };
            let there = work.outlines.own.iter().find(|one| is_of(one, &own.name, own.example));
            let is_as_before = match there {
                Some(there) => there.shapes.is_empty() && there.numbers.unwrap_or(work.outlines.all) == own.numbers,
                None => !here || work.outlines.all == own.numbers,
            };
            if is_as_before {
                continue;
            }
            let mut next = PageWork::clone(work);
            let list = &mut next.outlines.own;
            list.retain(|one| !is_of(one, &own.name, own.example));
            list.push(OwnOutline { name: own.name.clone(), example: own.example, numbers: Some(own.numbers), ..OwnOutline::default() });
            trace_pages::in_order(list);
            // What the font cannot hold stays out of it.
            if next.check().is_ok() {
                (*work, changed) = (Arc::new(next), true);
            }
        }
    }
    if changed {
        font.set_traced(&pages);
    }
}
