//! The whole way from scanned pages to glyphs in one command, `file.tracePages`, for the command line and for agents. The
//! window goes the same way step by step.
//!
//! | Step | Where |
//! |---|---|
//! | The files as pages | [`pages_of`] |
//! | What was done on them before | [`kept_pages`], left aside with `fresh` |
//! | Lines, and the letters of those with a text | [`glyphcraft_scan::reading`], pages side by side |
//! | Which drawings are taken | [`drawn::at_start`], or as told |
//! | Outlines | [`outlines`] |
//! | Into the font | [`add_traced::add`] |

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use glyphcraft_geom::{Affine, BezPath, Point, Rect};
use glyphcraft_imagery::{MAX_PIXELS, Rgba8, decode_rgba, sniff};
use glyphcraft_io_pdf::{PdfError, looks_like_pdf, render_pdf_page};
use glyphcraft_scan::drawn::{self, Choice, Drawn, MOST_AT_START};
use glyphcraft_scan::reading::{Line, Place, Reading};
use glyphcraft_scan::{Kind, Picture, ends, outline, tidy};
use serde_json::{Map, Value, json};

use super::add_traced::{self, Behind, Drawing, Existing, Options, Scanned};
use super::common::master_metrics;
use super::image::PDF_PIXELS_PER_POINT;
use super::*;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{At, OutlineNumbers, OutlineWork, OwnOutline, PageWork, Shape, plain_path};

use crate::EngineError;
use crate::kept_pages::{self, KeptPage};
use crate::page_work::{self, Numbers};
use crate::params::Params;
use crate::work::Token;

pub const ID: &str = "file.tracePages";

const MAX_FILES: usize = 500;
const MAX_PAGES: usize = 1_000;
/// Most pages a message names.
const MAX_NAMED: usize = 5;
/// Most lines of pages a message names, each with its place.
const MAX_PLACES: usize = 200;
/// Most examples of a letter that become drawings.
const MAX_DRAWINGS: usize = 32;
const THREADS: usize = 6;
/// Most pictures of pages held at once that are still to be read.
const TOGETHER: usize = 12;
/// How often the threads hear of a cancel.
const LOOK: Duration = Duration::from_millis(50);

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.tracePages",
            "Trace Pages",
            [],
            None,
            "{files: [paths] (PNG, JPEG, TIFF, PSD, PDF: every page), kind?: \"print\" | \"handwriting\" (default: print), invert?: bool (light letters on dark; default: found for each page), text?: string | [string | null] (what the pages say, a string for each page; one string is for the first; a line of it for each line of the page, or running text; letters are found only in lines that have a text, given here or kept), lines?: [{file?: path (one of `files`; default: the first), page?: number (from 1; default 1), line: number, text: string}] (the text of single lines, by the numbers of `untyped` in the answer; it goes before `text`, and an empty one takes the text of its line back), only?: [names] (default: every letter found), drawings?: 1 to 32 (most drawings of a letter; default: print the average alone, handwriting up to 5), letters?: [{name, average?: bool, drawings?, tolerance?, corners?, offset?, upright?, level?}] (other settings for single letters), tolerance?: units, corners?: degrees (default 38), offset?: units, upright?, level?: units (width given to upright and level stems), tidy?: 0 to 1 (default 0.75; handwriting only), joined?: bool (`entry` and `exit` where letters were cut from each other; default: when most were), master?: id, xHeight?: number (default: the master's), existing?: \"keep\" | \"replace\" | \"background\", alternatesInTurn?: bool (default: for handwriting), spacing?: bool (default true: sidebearings from the page), fresh?: bool (default false: a page whose work the font keeps is read with what was set, typed, repaired and chosen on it, and what is given here goes before that; true: that work is left aside and replaced; without it nothing is read when the font keeps one of the pages as the other kind)} read scanned pages, trace their letters and put them into the font as one step of Undo. The first drawing of a letter is the glyph, the others are its alternates; the scan each was made from is linked and lies behind it, with a mask around the letter and the adjustments of its page. The font keeps the work on each page, and Trace Pages opens it again. Names as for glyph.addTraced → {pages: [{file, page, lines, letters, keptWork?: true (it was read with the work the font kept), changed?: true (the file is another one than that work was done on), untyped?: [{line, x, y, width, height}] (the lines with ink and without a text: `line` is the number that the parameter `lines` takes; in the order of reading, with their places from the top left of the page in the units of the file)}], emptyPages?: [{file, page}] (no text was found on them), letters: [{name, examples, drawings}], failed: [{name, reason}], added, replaced, background, kept, count}",
            has_doc,
            trace_pages
        )
        .files(const { &[FileParam::read("files")] }),
    ]
}

/// What the caller says of the outlines, for all letters or for one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Given {
    pub tolerance: Option<f64>,
    pub corners: Option<f64>,
    pub offset: Option<f64>,
    pub upright: Option<f64>,
    pub level: Option<f64>,
    /// Most drawings.
    most: Option<usize>,
    average: Option<bool>,
}

impl Given {
    pub fn over(&self, base: outline::Settings) -> outline::Settings {
        let mut out = base;
        out.tolerance = self.tolerance.or(base.tolerance);
        out.corners = self.corners.unwrap_or(base.corners);
        out.offset = self.offset.unwrap_or(base.offset);
        out.upright = self.upright.or(base.upright);
        out.level = self.level.or(base.level);
        out
    }
}

const TOLERANCE: RangeInclusive<f64> = 0.01..=1_000.0;
const CORNERS: RangeInclusive<f64> = 6.0..=174.0;
const OFFSET: RangeInclusive<f64> = -1_000.0..=1_000.0;
const STEM: RangeInclusive<f64> = 0.1..=10_000.0;
pub(super) const X_HEIGHT: RangeInclusive<f64> = 1.0..=100_000.0;

pub(super) fn given(p: &Params, map: &Map<String, Value>) -> Result<Given> {
    let number = |key: &str, range: RangeInclusive<f64>| -> Result<Option<f64>> {
        let Some(v) = map.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
        let v = v.as_f64().filter(|v| range.contains(v));
        v.map(Some).ok_or_else(|| p.bad(format!("`{key}` is a number from {} to {}", range.start(), range.end())))
    };
    let most = match map.get("drawings").filter(|v| !v.is_null()) {
        Some(most) => {
            let most = most.as_u64().and_then(|most| usize::try_from(most).ok()).filter(|most| (1..=MAX_DRAWINGS).contains(most));
            Some(most.ok_or_else(|| p.bad(format!("`drawings` is a number from 1 to {MAX_DRAWINGS}")))?)
        }
        None => None,
    };
    Ok(Given {
        tolerance: number("tolerance", TOLERANCE)?,
        corners: number("corners", CORNERS)?,
        offset: number("offset", OFFSET)?,
        upright: number("upright", STEM)?,
        level: number("level", STEM)?,
        most,
        average: map.get("average").and_then(Value::as_bool),
    })
}

/// The numbers a font keeps, with how far handwriting is tidied. One that no command takes counts as not set.
pub(super) fn numbers_of(kept: &OutlineNumbers) -> (outline::Settings, f64) {
    let within = |v: Option<f64>, range: RangeInclusive<f64>| v.filter(|v| range.contains(v));
    let usual = outline::Settings::default();
    let outline = outline::Settings {
        tolerance: within(kept.tolerance, TOLERANCE),
        corners: within(kept.corners, CORNERS).unwrap_or(usual.corners),
        offset: within(kept.offset, OFFSET).unwrap_or(usual.offset),
        upright: within(kept.upright, STEM),
        level: within(kept.level, STEM),
        ..usual
    };
    (outline, kept.tidy.map(|percent| percent / 100.0).filter(|amount| (0.0..=1.0).contains(amount)).unwrap_or(tidy::DEFAULT_AMOUNT))
}

/// Ink on white paper.
pub(super) fn ink_of(image: &Rgba8) -> std::result::Result<Picture, String> {
    Picture::of_colours(image.width, image.height, &image.pixels).map_err(|e| e.to_string())
}

/// The pages of a file, one after the other, each with the size of a pixel in the units of the file: pixels, or points of a PDF.
fn pages_of(s: &Session, file: &str, mut each: impl FnMut(usize, Picture, f64, &str) -> Result<()>) -> Result<()> {
    let wrong = |why: String| EngineError::Io(format!("{file}: {why}"));
    let stored = add_traced::stored_path(s, file)?;
    let bytes = s.assets().read(&stored).map_err(|e| wrong(e.to_string()))?;
    let sum = crate::links::sum_of(&bytes);
    if !looks_like_pdf(&bytes) {
        if !sniff(&bytes).is_ok_and(|info| info.format.decodable()) {
            return Err(wrong("this is no PNG, JPEG, TIFF, PSD or PDF".into()));
        }
        let image = decode_rgba(&bytes, MAX_PIXELS).map_err(|e| wrong(e.to_string()))?;
        return each(0, ink_of(&image).map_err(wrong)?, 1.0, &sum);
    }
    for n in 0..MAX_PAGES {
        // As it is drawn behind a letter: pixel for pixel the same.
        match render_pdf_page(&bytes, n, PDF_PIXELS_PER_POINT, MAX_PIXELS) {
            Ok(page) => each(n, ink_of(&page.image).map_err(wrong)?, page.pixels_per_point.recip(), &sum)?,
            Err(PdfError::NoPage) if n > 0 => break,
            Err(e) => return Err(wrong(e.to_string())),
        }
    }
    Ok(())
}

fn scan_error(e: glyphcraft_scan::Error) -> EngineError {
    match e {
        glyphcraft_scan::Error::Cancelled => EngineError::Cancelled,
        other => EngineError::Io(other.to_string()),
    }
}

/// A page that waits to be read: its file, its number in it, the size of a pixel, the checksum, and the work on it.
type Waiting<'a> = (&'a str, usize, f64, String, Option<Arc<PageWork>>);

/// What one letter became: its drawings with their pictures, or why there are none.
type Traced = std::result::Result<Vec<(BezPath, Drawn)>, String>;

/// `work` for each of `count`, on several threads where there are such; an error when the command was cancelled. One that
/// panics is `None`.
pub(super) fn beside<T: Send>(count: usize, message: &str, work: impl Fn(usize, &dyn Fn() -> bool) -> T + Sync) -> Result<Vec<Option<T>>> {
    crate::work::plan(count);
    let mut out: Vec<Option<T>> = std::iter::repeat_with(|| None).take(count).collect();
    let mut take = |n: usize, one: Option<T>| {
        if let Some(slot) = out.get_mut(n) {
            *slot = one;
        }
        crate::work::advance(1, message);
    };
    if cfg!(target_arch = "wasm32") {
        for n in 0..count {
            crate::work::check()?;
            take(n, Some(work(n, &crate::work::cancelled)));
        }
        return Ok(out);
    }
    // A thread does not know of the work it does a part of.
    let (next, token) = (AtomicUsize::new(0), Token::new());
    let (send, done) = mpsc::channel();
    std::thread::scope(|threads| {
        for _ in 0..THREADS.min(count) {
            let (send, next, token, work) = (send.clone(), &next, &token, &work);
            threads.spawn(move || {
                let cancelled = || token.is_cancelled();
                for _ in 0..count {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n >= count || cancelled() {
                        break;
                    }
                    let one = crate::guard::catch_panic_in(ID, || crate::work::with(Arc::clone(token), None, || work(n, &cancelled))).ok();
                    if send.send((n, one)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send);
        // Ends when the last thread does.
        loop {
            match done.recv_timeout(LOOK) {
                Ok((n, one)) => take(n, one),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if crate::work::cancelled() {
                token.cancel();
            }
        }
    });
    crate::work::check()?;
    Ok(out)
}

/// A page that is to be read.
pub(super) struct ToRead<'a> {
    pub picture: Picture,
    /// The letter its file is called after.
    pub called: Option<String>,
    /// What the font keeps of it.
    pub work: Option<&'a PageWork>,
    pub invert: Option<bool>,
    pub text: Option<&'a str>,
    /// The text of single lines, by their place among the lines of the page. It goes before `text`.
    pub lines: Vec<(usize, &'a str)>,
}

/// Reads pages side by side, each as another one of the `empty` reading; `None` for a page without text.
pub(super) fn read_beside(empty: &Reading, pages: Vec<ToRead<'_>>) -> Result<Vec<std::result::Result<Option<Reading>, glyphcraft_scan::Error>>> {
    let pages: Vec<Mutex<Option<ToRead<'_>>>> = pages.into_iter().map(|page| Mutex::new(Some(page))).collect();
    let read = beside(pages.len(), "Reading pages", |n, cancel| {
        let ToRead { picture, called, work, invert, text, lines } = pages.get(n)?.lock().unwrap_or_else(PoisonError::into_inner).take()?;
        let size = (picture.width(), picture.height());
        let (mut page, ink) = work.map(|work| page_work::settings(work, size)).unwrap_or_default();
        page.invert = invert.or(page.invert);
        let mut reading = empty.clone();
        let read = || {
            let scan = reading.add_called(picture, called.as_deref(), page, ink, cancel)?;
            if let Some(work) = work {
                reading.restore(scan, &page_work::before(work, size), cancel)?;
            }
            if text.is_some() || !lines.is_empty() {
                reading.tell(scan, text, &lines, cancel)?;
            }
            Ok(())
        };
        Some(match read() {
            Ok(()) => Ok(Some(reading)),
            Err(glyphcraft_scan::Error::NoText) if lines.is_empty() => Ok(None),
            Err(e) => Err(e),
        })
    })?;
    Ok(read.into_iter().map(|one| one.flatten().unwrap_or(Err(glyphcraft_scan::Error::BadSetting("the page could not be read")))).collect())
}

/// The place of a line on its scan, from the top left, for a pixel of `unit`.
fn place_of_line(reading: &Reading, scan: usize, line: &Line, unit: f64) -> Option<[f64; 4]> {
    let page = reading.page(scan)?;
    let bounds = line.bounds;
    let corners = [(bounds.x0, bounds.y0), (bounds.x1, bounds.y0), (bounds.x0, bounds.y1), (bounds.x1, bounds.y1)];
    let around = corners.iter().map(|corner| page.to_scan(Point::from(*corner))).map(|at| Rect::from_points(at, at)).reduce(|a, b| a.union(b))?;
    Some([around.x0, around.y0, around.width(), around.height()].map(|v| (v * unit * 10.0).round() / 10.0))
}

/// The lines of a page that have ink and no text, with their numbers from 1 and their places.
fn untyped(reading: &Reading, scan: usize, unit: f64) -> Vec<Value> {
    let lines = reading.lines(scan);
    let bare = lines.iter().enumerate().filter(|(_, line)| line.typed.is_none() && line.bounds.area() > 0.0);
    let told = bare.filter_map(|(n, line)| {
        let [x, y, width, height] = place_of_line(reading, scan, line, unit)?;
        Some(json!({"line": n + 1, "x": x, "y": y, "width": width, "height": height}))
    });
    told.collect()
}

/// What the font keeps of the numbers of outlines: those that are not as at the start.
pub(super) fn kept_numbers(outline: &outline::Settings, tidied: f64) -> OutlineNumbers {
    let usual = outline::Settings::default();
    OutlineNumbers {
        tolerance: outline.tolerance,
        corners: Some(outline.corners).filter(|corners| *corners != usual.corners),
        offset: Some(outline.offset).filter(|offset| *offset != usual.offset),
        upright: outline.upright,
        level: outline.level,
        tidy: (tidied != tidy::DEFAULT_AMOUNT).then_some(100.0 * tidied),
    }
}

/// What each page says, in the order of the pages.
fn texts(p: &Params) -> Result<Vec<Option<String>>> {
    let wrong = || p.bad("`text` is a string, or a list with a string for each page");
    match p.get("text") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(text)) => Ok(vec![Some(text.clone())]),
        Some(Value::Array(pages)) => pages
            .iter()
            .map(|page| match page {
                Value::Null => Ok(None),
                Value::String(text) => Ok(Some(text.clone())),
                _ => Err(wrong()),
            })
            .collect(),
        Some(_) => Err(wrong()),
    }
}

/// The text of single lines, by the place of the file in `files` and the page in the file, from 0, and the number of the line.
type TextOfLines<'a> = BTreeMap<(usize, usize), Vec<(usize, &'a str)>>;

fn text_of_lines<'a>(p: &Params<'a>, files: &[&str]) -> Result<TextOfLines<'a>> {
    let mut out = TextOfLines::new();
    for one in p.opt_array("lines")?.into_iter().flatten() {
        let number = |key: &str, usual: Option<u64>| {
            let given = one.get(key).filter(|v| !v.is_null()).map_or(usual, Value::as_u64);
            let given = given.and_then(|n| usize::try_from(n).ok()?.checked_sub(1));
            given.ok_or_else(|| p.bad(format!("each of `lines` has a `{key}` from 1 on")))
        };
        let text = one.get("text").and_then(Value::as_str).ok_or_else(|| p.bad("each of `lines` has a `text`"))?;
        let file = match one.get("file").filter(|v| !v.is_null()) {
            None => 0,
            Some(name) => {
                files.iter().position(|file| name.as_str() == Some(file)).ok_or_else(|| p.bad(format!("`lines`: {name} is none of `files`")))?
            }
        };
        out.entry((file, number("page", Some(1))?)).or_default().push((number("line", None)?, text));
    }
    Ok(out)
}

fn trace_pages(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ID, v)?;
    let files = p.strings("files")?;
    if files.is_empty() || files.len() > MAX_FILES {
        return Err(p.bad(format!("`files` names 1 to {MAX_FILES} files")));
    }
    let font = s.font()?;
    let mut kept: HashMap<(String, usize), KeptPage> = HashMap::new();
    if !p.bool_or("fresh", false)? {
        for (page, _) in kept_pages::all(font) {
            let number = usize::try_from(page.page).unwrap_or(usize::MAX);
            kept.insert((plain_path(&page.file).to_owned(), number), page);
        }
    }
    let stored = files.iter().map(|file| Ok(plain_path(&add_traced::stored_path(s, file)?).to_owned())).collect::<Result<Vec<String>>>()?;
    // The settings of the first page that was worked on are those of all pages, as in the window.
    let first = stored.iter().find_map(|file| kept.iter().filter(|((own, _), _)| own == file).min_by_key(|((_, page), _)| *page));
    let first = first.map(|(_, page)| Arc::clone(&page.work));
    let kind = match p.opt_str("kind")? {
        None => first.as_deref().map_or(Kind::Print, page_work::kind_of),
        Some("print") => Kind::Print,
        Some("handwriting") => Kind::Handwriting,
        Some(other) => return Err(p.bad(format!("`kind` is \"print\" or \"handwriting\", not \"{other}\""))),
    };
    let first = first.as_deref();
    // Read as the other kind, a page would lose what was chosen and set on it.
    let mut others: Vec<(usize, usize)> = Vec::new();
    for ((file, page), own) in &kept {
        if let Some(at) = stored.iter().position(|own| own == file).filter(|_| page_work::kind_of(&own.work) != kind) {
            others.push((at, *page));
        }
    }
    others.sort_unstable();
    if !others.is_empty() {
        let name = |at: usize| files.get(at).and_then(|file| std::path::Path::new(file).file_name()).unwrap_or_default().to_string_lossy();
        let named = |(at, page): &(usize, usize)| if *page > 1 { format!("{}, page {page}", name(*at)) } else { name(*at).into_owned() };
        let more = others.len().saturating_sub(MAX_NAMED);
        let mut named: Vec<String> = others.iter().take(MAX_NAMED).map(named).collect();
        if more > 0 {
            named.push(format!("{more} more"));
        }
        return Err(p.bad(page_work::other_kind(&named, kind)));
    }
    let texts = texts(&p)?;
    let mut of_lines = text_of_lines(&p, &files)?;
    let empty = Map::new();
    let for_all = given(&p, v.as_object().unwrap_or(&empty))?;
    let mut single: HashMap<&str, Given> = HashMap::new();
    for one in p.opt_array("letters")?.into_iter().flatten() {
        let (Some(map), Some(name)) = (one.as_object(), one.get("name").and_then(Value::as_str)) else {
            return Err(p.bad("each of `letters` has a `name`"));
        };
        single.insert(name, given(&p, map)?);
    }
    let tidied = p.opt_f64("tidy")?;
    if tidied.is_some_and(|amount| !(0.0..=1.0).contains(&amount)) {
        return Err(p.bad("`tidy` is a number from 0 to 1"));
    }
    let (of_all, amount) = first.map_or((outline::Settings::default(), tidy::DEFAULT_AMOUNT), |work| numbers_of(&work.outlines.all));
    let (of_all, amount) = (for_all.over(of_all), tidied.unwrap_or(amount));
    let only = p.opt_strings("only")?;
    let master = match p.opt_str("master")? {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?,
        None => font.default_master()?,
    };
    let chosen_height = p.opt_f64("xHeight")?.or_else(|| first.and_then(|work| work.outlines.x_height).filter(|height| X_HEIGHT.contains(height)));
    let x_height = chosen_height.unwrap_or_else(|| master_metrics(font, master).x_height);
    if !X_HEIGHT.contains(&x_height) {
        return Err(p.bad("`xHeight` is a number from 1 to 100000"));
    }
    let options = Options {
        master: Some(master.id.clone()),
        existing: Existing::read(&p)?,
        space: None,
        in_turn: p.bool_or("alternatesInTurn", kind == Kind::Handwriting && !first.is_some_and(|work| work.outlines.not_in_turn))?,
    };

    let cancel: &dyn Fn() -> bool = &crate::work::cancelled;
    let mut reading = Reading::new(kind);
    if let Some((x_height, capitals)) = page_work::heights(font, &master.id) {
        reading.for_font(x_height, capitals);
    }
    let empty_reading = reading.clone();
    let data = GlyphData::new().map_err(|e| EngineError::Io(e.to_string()))?;
    let mut sources: Vec<(String, usize, f64)> = Vec::new();
    let mut sums: Vec<String> = Vec::new();
    let invert = p.get("invert").map(|_| p.bool_or("invert", false)).transpose()?;
    // For each page of the reading, the work on it that the font keeps.
    let mut works: Vec<Option<Arc<PageWork>>> = Vec::new();
    let mut empty_pages: Vec<Value> = Vec::new();
    let mut count = 0usize;
    let mut waiting: Vec<(Waiting<'_>, ToRead<'_>)> = Vec::new();
    let mut read = |waiting: &mut Vec<(Waiting<'_>, ToRead<'_>)>| -> Result<()> {
        let (waited, pages): (Vec<_>, Vec<_>) = waiting.drain(..).unzip();
        for ((file, n, unit, sum, work), read) in waited.into_iter().zip(read_beside(&empty_reading, pages)?) {
            let named = |e| match e {
                glyphcraft_scan::Error::Cancelled => EngineError::Cancelled,
                e => EngineError::Io(format!("{file}, page {}: {e}", n + 1)),
            };
            match read.map_err(named)? {
                Some(one) => reading.append(one).map_err(scan_error)?,
                // An empty page of a book keeps the others.
                None => {
                    empty_pages.push(json!({"file": file, "page": n + 1}));
                    continue;
                }
            }
            sources.push((file.to_owned(), n + 1, unit));
            sums.push(sum);
            works.push(work);
        }
        Ok(())
    };
    for (at, (file, stored)) in files.iter().zip(&stored).enumerate() {
        pages_of(s, file, |n, picture, unit, sum| {
            if count >= MAX_PAGES {
                return Err(p.bad(format!("more than {MAX_PAGES} pages")));
            }
            let work = kept.get(&(stored.clone(), n + 1)).map(|page| &page.work);
            let called = page_work::letter_of_file(&data, std::path::Path::new(file)).filter(|_| n == 0);
            let text = texts.get(count).and_then(Option::as_deref);
            let lines = of_lines.remove(&(at, n)).unwrap_or_default();
            let to_read = ToRead { picture, called, work: work.map(Arc::as_ref), invert, text, lines };
            waiting.push(((file, n, unit, sum.to_owned(), work.cloned()), to_read));
            count += 1;
            if waiting.len() >= TOGETHER { read(&mut waiting) } else { Ok(()) }
        })?;
    }
    read(&mut waiting)?;
    if let Some(((at, page), _)) = of_lines.first_key_value() {
        return Err(p.bad(format!("`lines`: {} has no page {}", files.get(*at).unwrap_or(&""), page + 1)));
    }
    if sources.is_empty() {
        return Err(scan_error(glyphcraft_scan::Error::NoText));
    }

    let examples = reading.examples();
    let wanted = |name: &str| only.as_ref().is_none_or(|only| only.contains(&name));
    let letters: Vec<(&String, &Vec<Place>)> = examples.iter().filter(|(name, _)| wanted(name)).collect();
    if letters.is_empty() {
        if !examples.is_empty() {
            return Err(p.bad("none of the letters in `only` is on the pages"));
        }
        if (0..sources.len()).any(|scan| reading.lines(scan).iter().any(|line| line.typed.is_some())) {
            return Err(p.bad("no letter was found for the text of the pages"));
        }
        let mut room = MAX_PLACES;
        let pages = sources.iter().enumerate().take(MAX_NAMED).map(|(scan, (file, page, unit))| {
            let mut places = untyped(&reading, scan, *unit);
            places.truncate(room);
            room -= places.len().min(room);
            json!({"file": file, "page": page, "lines": reading.lines(scan).len(), "untyped": places})
        });
        let pages: Value = pages.collect();
        return Err(p.bad(format!("no line of the pages has a text: give `text` for a page, or `lines` for single lines of it: {pages}")));
    }
    let before = Earlier::of(&reading, &works, kind, &examples);
    let choices = beside(letters.len(), "Choosing drawings", |n, cancel| {
        let (name, places) = letters.get(n)?;
        let own = single.get(name.as_str()).copied().unwrap_or_default();
        let (most, average) = (own.most.or(for_all.most), own.average.or(for_all.average));
        if most.is_none()
            && average.is_none()
            && let Some(choice) = before.choices.get(name.as_str())
        {
            return Some(choice.clone());
        }
        let mut choice = drawn::at_start(&reading, name, places, most.unwrap_or(MOST_AT_START), cancel).ok()?;
        if kind == Kind::Print {
            choice.average = average.unwrap_or(true);
            let more = most.unwrap_or(1).saturating_sub(usize::from(choice.average));
            choice.examples = drawn::best_prints(&reading, name, more, cancel).ok()?;
        }
        Some(choice)
    })?;
    let (mut taken, mut failed) = (Vec::new(), Vec::new());
    for ((name, _), choice) in letters.iter().zip(choices) {
        match choice.flatten() {
            Some(choice) => taken.push(choice),
            None => failed.push(json!({"name": name, "reason": "no example could be cut out of the page"})),
        }
    }
    let joined = p.bool_or("joined", drawn::joined(&reading))?;
    let hand = Hand::of(&reading, &taken, joined, cancel).map_err(scan_error)?;
    // What a drawing is traced with, and how far it is tidied: a letter's own numbers, else those of all; what the caller says goes before.
    let numbers_for = |name: &str, place: Option<Place>| {
        let own = before.outline(name, place).and_then(|own| own.numbers.as_ref()).map(numbers_of);
        let (outline, tidy) = own.map_or((of_all, amount), |(outline, tidy)| (for_all.over(outline), tidied.unwrap_or(tidy)));
        (single.get(name).map_or(outline, |given| given.over(outline)), tidy)
    };
    let traced = beside(taken.len(), "Tracing", |n, cancel| {
        let choice = taken.get(n)?;
        let places = places_of(choice);
        let numbers = places.iter().map(|place| numbers_for(&choice.name, *place)).collect::<Vec<_>>();
        let by_hand = places.iter().map(|place| before.by_hand(&choice.name, *place, x_height)).collect::<Vec<_>>();
        Some(outlines(&reading, choice, hand, x_height, (&numbers, &by_hand), cancel))
    })?;

    let rooms = p.bool_or("spacing", true)?.then(|| drawn::rooms(&reading));
    let (mut drawings, mut listed) = (Vec::new(), Vec::new());
    for (choice, traced) in taken.iter().zip(traced) {
        let name = &choice.name;
        let made = match traced.flatten().unwrap_or_else(|| Err("it could not be traced".to_owned())) {
            Ok(made) => made,
            Err(why) => {
                failed.push(json!({"name": name, "reason": why}));
                continue;
            }
        };
        listed.push(json!({"name": name, "examples": examples.get(name).map_or(0, Vec::len), "drawings": made.len()}));
        let room = rooms.as_ref().map(|rooms| rooms.of(name).map(|room| room * x_height));
        for (outline, drawn) in made {
            let cut = |at: Option<Point>| at.filter(|_| joined).map(|at| drawn.cut_in_units(at, x_height));
            drawings.push(Drawing {
                name: name.clone(),
                outline,
                left: room.map(|[left, _]| left),
                right: room.map(|[_, right]| right),
                left_cut: cut(drawn.left_cut),
                right_cut: cut(drawn.right_cut),
                behind: drawn
                    .behind
                    .as_ref()
                    .and_then(|behind| Some((behind.scan, sources.get(behind.scan)?.2)))
                    .and_then(|(scan, unit)| drawn.lying(&reading, scan, unit, x_height))
                    .map(Behind::Scan),
            });
        }
    }
    if drawings.is_empty() {
        return Err(p.bad("no letter could be traced"));
    }
    let options = Options { space: rooms.map(|rooms| rooms.space() * x_height), ..options };
    // The numbers of single letters go with each of their drawings. What was set for letters that are not traced this time stays.
    let own_outlines = |scan: usize| -> Vec<OwnOutline> {
        let Some((size, page)) = reading.size(scan).zip(reading.page(scan)) else { return Vec::new() };
        let lines = reading.lines(scan);
        let mut out = Vec::new();
        let mut told: HashSet<(&str, Option<Place>)> = HashSet::new();
        for choice in &taken {
            let here = examples.get(&choice.name).is_some_and(|places| places.iter().any(|place| place.0 == scan));
            for place in places_of(choice).into_iter().filter(|place| place.map_or(here, |place| place.0 == scan)) {
                let own = before.outline(&choice.name, place);
                let numbers = (single.contains_key(choice.name.as_str()) || own.is_some_and(|own| own.numbers.is_some())).then(|| {
                    let (outline, tidy) = numbers_for(&choice.name, place);
                    kept_numbers(&outline, tidy)
                });
                if own.is_none() && numbers.is_none() {
                    continue;
                }
                let example = match place {
                    Some(place) => {
                        let Some(letter) = lines.get(place.1).and_then(|line| line.letters.get(place.2)) else { continue };
                        Some(page_work::kept(page.to_scan(letter.bounds.center()), size))
                    }
                    None => None,
                };
                let own = own.cloned().unwrap_or_default();
                told.insert((choice.name.as_str(), place));
                out.push(OwnOutline { name: choice.name.clone(), example, numbers, ..own });
            }
        }
        let others =
            before.outlines.iter().filter(|own| own.scan == scan && (own.is_lost() || !told.contains(&(own.outline.name.as_str(), own.place))));
        out.extend(others.map(|own| own.outline.clone()));
        out
    };
    let traced: HashSet<&str> = taken.iter().map(|choice| choice.name.as_str()).collect();
    let others = || before.choices.values().filter(|choice| !traced.contains(choice.name.as_str()));
    let mut numbers = before.numbers.clone();
    let is_read = |page: &KeptPage| works.iter().flatten().any(|own| Arc::ptr_eq(own, &page.work));
    let sets: HashSet<&String> = kept.values().filter(|page| is_read(page)).filter_map(|page| page.set.as_ref()).collect();
    for page in kept.values().filter(|page| !is_read(page) && page.set.as_ref().is_some_and(|set| sets.contains(set))) {
        numbers.elsewhere(&page.work);
    }
    for (scan, work) in works.iter().enumerate() {
        if let Some(work) = work {
            numbers.leave(&reading, scan, work);
        }
    }
    let work = |scan: usize| {
        let outlines = OutlineWork {
            all: kept_numbers(&of_all, amount),
            own: own_outlines(scan),
            x_height: chosen_height,
            not_in_turn: kind == Kind::Handwriting && !options.in_turn,
        };
        page_work::of(&reading, scan, sums.get(scan)?, (taken.iter().chain(others()).cloned(), &numbers), outlines).map(Arc::new)
    };
    let pages: Vec<Scanned> = sources
        .iter()
        .enumerate()
        .map(|(scan, (file, page, _))| Scanned {
            file: file.clone(),
            page: u32::try_from(*page).unwrap_or(u32::MAX),
            sum: sums.get(scan).cloned(),
            adjustments: reading.steps(scan).iter().map(crate::scan_view::kind_of).collect(),
            work: work(scan),
        })
        .collect();
    let mut reply = add_traced::add(s, &p, drawings, &pages, &options)?;
    if let Some(reply) = reply.as_object_mut() {
        let pages = sources.iter().enumerate().map(|(scan, (file, page, unit))| {
            let lines = reading.lines(scan);
            let letters: usize = lines.iter().map(|line| line.letters.len()).sum();
            let mut told = json!({"file": file, "page": page, "lines": lines.len(), "letters": letters});
            let untyped = untyped(&reading, scan, *unit);
            if let Some(told) = told.as_object_mut().filter(|_| !untyped.is_empty()) {
                told.insert("untyped".into(), untyped.into());
            }
            if let (Some(work), Some(told)) = (works.get(scan).and_then(Option::as_ref), told.as_object_mut()) {
                told.insert("keptWork".into(), true.into());
                if work.sum.is_some() && work.sum.as_ref() != sums.get(scan) {
                    told.insert("changed".into(), true.into());
                }
            }
            told
        });
        reply.insert("pages".into(), pages.collect());
        if !empty_pages.is_empty() {
            reply.insert("emptyPages".into(), empty_pages.into());
        }
        reply.insert("letters".into(), listed.into());
        reply.insert("failed".into(), failed.into());
    }
    Ok(reply)
}

/// What was chosen and set for the letters of pages whose work the font keeps, with the places it is at now.
pub(super) struct Earlier {
    /// By the name of the letter.
    pub choices: BTreeMap<String, Choice>,
    numbers: Numbers,
    outlines: Vec<EarlierOutline>,
}

struct EarlierOutline {
    scan: usize,
    /// The example; `None` for the average, and for an example that is not found.
    place: Option<Place>,
    outline: OwnOutline,
}

impl EarlierOutline {
    fn is_lost(&self) -> bool {
        self.place.is_none() && self.outline.example.is_some()
    }
}

impl Earlier {
    /// Only from pages of this `kind`.
    pub fn of(reading: &Reading, works: &[Option<Arc<PageWork>>], kind: Kind, examples: &BTreeMap<String, Vec<Place>>) -> Earlier {
        let mut out = Earlier { choices: BTreeMap::new(), numbers: Numbers::default(), outlines: Vec::new() };
        let mut ordered: BTreeMap<String, Vec<(u32, Place)>> = BTreeMap::new();
        for (scan, work) in works.iter().enumerate() {
            let Some(work) = work.as_deref().filter(|work| page_work::kind_of(work) == kind) else { continue };
            let Some((size, page)) = reading.size(scan).zip(reading.page(scan)) else { continue };
            let lines = reading.lines(scan);
            let find = |name: &str, at: At| {
                let at = page.from_scan(page_work::place(at, size));
                let here = examples.get(name)?.iter().filter(|place| place.0 == scan);
                here.copied().find(|place| {
                    let letter = lines.get(place.1).and_then(|line| line.letters.get(place.2));
                    letter.is_some_and(|letter| letter.bounds.contains(at))
                })
            };
            for one in work.letters.iter().filter(|one| examples.contains_key(&one.name)) {
                let choice = out.choices.entry(one.name.clone()).or_insert_with(|| Choice { name: one.name.clone(), ..Choice::default() });
                choice.average |= one.average && kind == Kind::Print;
                let found = one.in_order().filter_map(|(nth, at)| Some((nth, find(&one.name, at)?)));
                ordered.entry(one.name.clone()).or_default().extend(found);
            }
            out.outlines.extend(work.outlines.own.iter().map(|own| EarlierOutline {
                scan,
                place: own.example.and_then(|at| find(&own.name, at)),
                outline: own.clone(),
            }));
        }
        for (name, mut places) in ordered {
            places.sort_by_key(|(nth, _)| *nth);
            let Some(choice) = out.choices.get_mut(&name) else { continue };
            for (nth, place) in places {
                if !choice.examples.contains(&place) {
                    choice.examples.push(place);
                    out.numbers.know(&name, place, nth);
                }
            }
        }
        // A letter none of whose examples is found is chosen anew.
        out.choices.retain(|_, choice| choice.average || !choice.examples.is_empty());
        out
    }

    fn outline(&self, name: &str, place: Option<Place>) -> Option<&OwnOutline> {
        let own = self.outlines.iter().find(|own| own.place == place && own.outline.name == name && !own.is_lost());
        own.map(|own| &own.outline)
    }

    /// How far the example at `place` is tidied, where all letters are by `usual`.
    pub fn tidied(&self, name: &str, place: Place, usual: f64) -> f64 {
        self.outline(name, Some(place)).and_then(|own| own.numbers.as_ref()).map_or(usual, |own| numbers_of(own).1)
    }

    /// The outline somebody drew by hand, for letters of the height `x_height`.
    fn by_hand(&self, name: &str, place: Option<Place>, x_height: f64) -> Option<BezPath> {
        let own = self.outline(name, place)?;
        let height = own.x_height.filter(|height| X_HEIGHT.contains(height))?;
        let paths = own.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { path.to_bez().ok() } else { None });
        let path: BezPath = paths.flatten().collect();
        (!path.elements().is_empty()).then(|| Affine::scale(x_height / height) * path)
    }
}

/// The drawings of a letter in the order [`drawn::draw`] gives them: the average, which is `None`, and its examples.
fn places_of(choice: &Choice) -> Vec<Option<Place>> {
    choice.average.then_some(None).into_iter().chain(choice.examples.iter().copied().map(Some)).collect()
}

/// How handwriting is evened out.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hand {
    pen: Option<f64>,
    /// The height at which joined letters meet.
    meet: Option<f64>,
}

impl Hand {
    /// By all letters that are taken; `joined`: they are to meet.
    pub fn of(reading: &Reading, taken: &[Choice], joined: bool, cancel: &dyn Fn() -> bool) -> std::result::Result<Hand, glyphcraft_scan::Error> {
        Ok(Hand { pen: drawn::pen(reading, taken, cancel)?, meet: if joined { ends::height(reading, taken, cancel)? } else { None } })
    }
}

/// The pictures the drawings of one letter are traced from, one for each of [`places_of`]. Handwriting has no average: each amount is
/// that of an example.
pub(super) fn pictures(
    reading: &Reading,
    choice: &Choice,
    hand: Hand,
    tidied: &[f64],
    cancel: &dyn Fn() -> bool,
) -> std::result::Result<Vec<Drawn>, glyphcraft_scan::Error> {
    let all = drawn::draw(reading, choice, hand.pen, tidied, cancel)?;
    let Some(height) = hand.meet else { return Ok(all) };
    all.into_iter().map(|drawn| ends::meet(drawn, height)).collect()
}

/// The drawings of one letter with their pictures. For each of [`places_of`] there are its numbers and the outline drawn by hand.
fn outlines(
    reading: &Reading,
    choice: &Choice,
    hand: Hand,
    x_height: f64,
    (numbers, by_hand): (&[(outline::Settings, f64)], &[Option<BezPath>]),
    cancel: &dyn Fn() -> bool,
) -> Traced {
    let amounts: Vec<f64> = numbers.iter().map(|(_, tidy)| *tidy).collect();
    let pictures = pictures(reading, choice, hand, &amounts, cancel).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(pictures.len());
    for ((drawn, (settings, _)), by_hand) in pictures.into_iter().zip(numbers).zip(by_hand) {
        if let Some(path) = by_hand {
            out.push((path.clone(), drawn));
            continue;
        }
        let settings = outline::Settings { tolerance: settings.tolerance.or(Some(outline::usual_tolerance(x_height))), ..*settings };
        let traced = outline::trace(&drawn.picture, &drawn.scale(x_height), &settings, cancel).map_err(|e| e.to_string())?;
        let mut path = BezPath::new();
        for one in traced.paths {
            path.extend(one);
        }
        if !path.elements().is_empty() {
            out.push((path, drawn));
        }
    }
    if out.is_empty() { Err("there is no ink left".to_owned()) } else { Ok(out) }
}
