//! The whole way from scanned pages to glyphs in one command, `file.tracePages`, for the command line and for agents. The
//! window goes the same way step by step.
//!
//! | Step | Where |
//! |---|---|
//! | The files as pages | [`pages_of`] |
//! | Lines, letters and their names | [`glyphcraft_scan::reading`], with the fonts of [`crate::compare_fonts`] |
//! | Which drawings are taken | [`drawn::at_start`], or as told |
//! | Outlines | [`outlines`] |
//! | Into the font | [`add_traced::add`] |

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use glyphcraft_geom::{BezPath, Point};
use glyphcraft_imagery::{MAX_PIXELS, Rgba8, decode_rgba, sniff};
use glyphcraft_io_pdf::{PdfError, looks_like_pdf, render_pdf_page};
use glyphcraft_scan::drawn::{self, Choice, Drawn, MOST_AT_START};
use glyphcraft_scan::reading::{Place, Reading};
use glyphcraft_scan::scripts::Script;
use glyphcraft_scan::{Kind, Picture, ends, ink, outline, page, tidy};
use serde_json::{Map, Value, json};

use super::add_traced::{self, Behind, Drawing, Existing, Options, Scanned};
use super::common::master_metrics;
use super::image::PDF_PIXELS_PER_POINT;
use super::*;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{At, OutlineNumbers, OutlineWork, OwnOutline};

use crate::EngineError;
use crate::compare_fonts::{self, Letters};
use crate::page_work;
use crate::params::Params;

pub const ID: &str = "file.tracePages";

const MAX_FILES: usize = 500;
const MAX_PAGES: usize = 1_000;
/// Most examples of a letter that become drawings.
const MAX_DRAWINGS: usize = 32;
const THREADS: usize = 6;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.tracePages",
            "Trace Pages",
            [],
            None,
            "{files: [paths] (PNG, JPEG, TIFF, PSD, PDF: every page), kind?: \"print\" | \"handwriting\" (default: print), invert?: bool (light letters on dark; default: found for each page), script?: \"latin\" | \"greek\" | \"cyrillic\" | \"hebrew\" (default: latin; the letters that are suggested where nothing is typed), text?: string | [string | null] (what the pages say, a string for each page; one string is for the first), only?: [names] (default: every letter found), drawings?: 1 to 32 (most drawings of a letter; default: print the average alone, handwriting up to 5), letters?: [{name, average?: bool, drawings?, tolerance?, corners?, offset?, upright?, level?}] (other settings for single letters), tolerance?: units, corners?: degrees (default 38), offset?: units, upright?, level?: units (width given to upright and level stems), tidy?: 0 to 1 (default 0.75; handwriting only), joined?: bool (`entry` and `exit` where letters were cut from each other; default: when most were), master?: id, xHeight?: number (default: the master's), existing?: \"keep\" | \"replace\" | \"background\", alternatesInTurn?: bool (default: for handwriting), spacing?: bool (default true: sidebearings from the page), computerFonts?: bool (default true: compare with the fonts on this computer too)} read scanned pages, trace their letters and put them into the font as one step of Undo. The first drawing of a letter is the glyph, the others are its alternates; the scan each was made from is linked and lies behind it, with a mask around the letter and the adjustments of its page. The font keeps the work on each page, and Trace Pages opens it again. Names as for glyph.addTraced → {pages: [{file, page, lines, letters}], emptyPages?: [{file, page}] (no text was found on them), letters: [{name, examples, drawings}], failed: [{name, reason}], added, replaced, background, kept, count}",
            has_doc,
            trace_pages
        )
        .files(const { &[FileParam::read("files")] }),
    ]
}

/// What the letters are traced with.
#[derive(Clone, Copy, Debug)]
struct Numbers {
    outline: outline::Settings,
    /// Most drawings.
    most: Option<usize>,
    average: Option<bool>,
}

fn numbers(p: &Params, given: &Map<String, Value>, base: Numbers) -> Result<Numbers> {
    let number = |key: &str, least: f64, most: f64| -> Result<Option<f64>> {
        let Some(v) = given.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
        let v = v.as_f64().filter(|v| (least..=most).contains(v));
        v.map(Some).ok_or_else(|| p.bad(format!("`{key}` is a number from {least} to {most}")))
    };
    let mut out = base;
    out.outline.tolerance = number("tolerance", 0.01, 1_000.0)?.or(base.outline.tolerance);
    out.outline.corners = number("corners", 6.0, 174.0)?.unwrap_or(base.outline.corners);
    out.outline.offset = number("offset", -1_000.0, 1_000.0)?.unwrap_or(base.outline.offset);
    out.outline.upright = number("upright", 0.1, 10_000.0)?.or(base.outline.upright);
    out.outline.level = number("level", 0.1, 10_000.0)?.or(base.outline.level);
    if let Some(most) = given.get("drawings").filter(|v| !v.is_null()) {
        let most = most.as_u64().and_then(|most| usize::try_from(most).ok()).filter(|most| (1..=MAX_DRAWINGS).contains(most));
        out.most = Some(most.ok_or_else(|| p.bad(format!("`drawings` is a number from 1 to {MAX_DRAWINGS}")))?);
    }
    out.average = given.get("average").and_then(Value::as_bool).or(base.average);
    Ok(out)
}

/// Ink on white paper.
fn ink_of(image: &Rgba8) -> std::result::Result<Picture, String> {
    let dark = |pixel: &[u8]| {
        let &[r, g, b, a] = pixel else { return 0 };
        let a = u32::from(a);
        let [r, g, b] = [r, g, b].map(|c| (u32::from(c) * a + 255 * (255 - a)) / 255);
        255 - ((77 * r + 150 * g + 29 * b) >> 8).min(255) as u8
    };
    Picture::new(image.width, image.height, image.pixels.chunks_exact(4).map(dark).collect()).map_err(|e| e.to_string())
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

/// What one letter became: its drawings with their pictures, or why there are none.
type Traced = std::result::Result<Vec<(BezPath, Drawn)>, String>;

/// `work` for each of `count`, on several threads where there are such; an error when the command was cancelled. One that
/// panics is `None`.
fn beside<T: Send>(count: usize, message: &str, work: impl Fn(usize, &dyn Fn() -> bool) -> T + Sync) -> Result<Vec<Option<T>>> {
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
    let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
    let (send, done) = mpsc::channel();
    std::thread::scope(|threads| {
        for _ in 0..THREADS.min(count) {
            let (send, next, stop, work) = (send.clone(), &next, &stop, &work);
            threads.spawn(move || {
                let cancelled = || stop.load(Ordering::Relaxed);
                for _ in 0..count {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n >= count || cancelled() {
                        break;
                    }
                    let one = crate::guard::catch_panic_in(ID, || work(n, &cancelled)).ok();
                    if send.send((n, one)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send);
        // Ends when the last thread does.
        for (n, one) in &done {
            take(n, one);
            if crate::work::cancelled() {
                stop.store(true, Ordering::Relaxed);
            }
        }
    });
    crate::work::check()?;
    Ok(out)
}

fn script_of(p: &Params) -> Result<Script> {
    let Some(id) = p.opt_str("script")? else { return Ok(Script::Latin) };
    page_work::script_of(id).ok_or_else(|| p.bad(format!("`script` is \"latin\", \"greek\", \"cyrillic\" or \"hebrew\", not \"{id}\"")))
}

/// What the font keeps of the numbers of outlines: those that are not as at the start.
fn kept_numbers(outline: &outline::Settings, tidied: f64) -> OutlineNumbers {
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

fn trace_pages(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ID, v)?;
    let files = p.strings("files")?;
    if files.is_empty() || files.len() > MAX_FILES {
        return Err(p.bad(format!("`files` names 1 to {MAX_FILES} files")));
    }
    let kind = match p.opt_str("kind")? {
        None | Some("print") => Kind::Print,
        Some("handwriting") => Kind::Handwriting,
        Some(other) => return Err(p.bad(format!("`kind` is \"print\" or \"handwriting\", not \"{other}\""))),
    };
    let (script, texts) = (script_of(&p)?, texts(&p)?);
    let empty = Map::new();
    let of_all = numbers(&p, v.as_object().unwrap_or(&empty), Numbers { outline: outline::Settings::default(), most: None, average: None })?;
    let mut single: HashMap<&str, Numbers> = HashMap::new();
    for one in p.opt_array("letters")?.into_iter().flatten() {
        let (Some(map), Some(name)) = (one.as_object(), one.get("name").and_then(Value::as_str)) else {
            return Err(p.bad("each of `letters` has a `name`"));
        };
        single.insert(name, numbers(&p, map, of_all)?);
    }
    let amount = p.opt_f64("tidy")?.unwrap_or(tidy::DEFAULT_AMOUNT);
    if !(0.0..=1.0).contains(&amount) {
        return Err(p.bad("`tidy` is a number from 0 to 1"));
    }
    let only = p.opt_strings("only")?;
    let font = s.font()?;
    let master = match p.opt_str("master")? {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?,
        None => font.default_master()?,
    };
    let x_height = p.opt_f64("xHeight")?.unwrap_or_else(|| master_metrics(font, master).x_height);
    if !(1.0..=100_000.0).contains(&x_height) {
        return Err(p.bad("`xHeight` is a number from 1 to 100000"));
    }
    let options = Options {
        master: Some(master.id.clone()),
        existing: Existing::read(&p)?,
        space: None,
        in_turn: p.bool_or("alternatesInTurn", kind == Kind::Handwriting)?,
    };

    let cancel: &dyn Fn() -> bool = &crate::work::cancelled;
    let own: Option<Letters> = compare_fonts::of_font(font, &master.id, script);
    let mut reading = Reading::new(kind);
    if p.bool_or("computerFonts", true)? {
        let others = compare_fonts::on_computer(script, kind, cancel);
        compare_fonts::hand_to(&mut reading, own.iter().chain(others.iter()));
    } else {
        compare_fonts::hand_to(&mut reading, own.iter());
    }
    if let Some((x_height, capitals)) = compare_fonts::heights(font, &master.id) {
        reading.for_font(x_height, capitals);
    }
    let data = GlyphData::new().map_err(|e| EngineError::Io(e.to_string()))?;
    let mut sources: Vec<(String, usize, f64)> = Vec::new();
    let mut sums: Vec<String> = Vec::new();
    let invert = p.get("invert").map(|_| p.bool_or("invert", false)).transpose()?;
    let straight = page::Settings { invert, ..page::Settings::default() };
    // The number in the reading of each page of the files; none for an empty one.
    let (mut numbers, mut empty_pages): (Vec<Option<usize>>, Vec<Value>) = (Vec::new(), Vec::new());
    for file in &files {
        pages_of(s, file, |n, picture, unit, sum| {
            if numbers.len() >= MAX_PAGES {
                return Err(p.bad(format!("more than {MAX_PAGES} pages")));
            }
            let called = compare_fonts::letter_of_file(&data, std::path::Path::new(file)).filter(|_| n == 0);
            match reading.add_called(picture, called.as_deref(), straight, ink::Settings::default(), cancel) {
                Ok(scan) => numbers.push(Some(scan)),
                // An empty page of a book keeps the others.
                Err(glyphcraft_scan::Error::NoText) => {
                    numbers.push(None);
                    empty_pages.push(json!({"file": file, "page": n + 1}));
                    return Ok(());
                }
                Err(e) => return Err(scan_error(e)),
            }
            sources.push(((*file).to_owned(), n + 1, unit));
            sums.push(sum.to_owned());
            Ok(())
        })?;
    }
    if sources.is_empty() {
        return Err(scan_error(glyphcraft_scan::Error::NoText));
    }
    for (scan, text) in numbers.iter().zip(&texts) {
        if let (Some(scan), Some(text)) = (scan, text) {
            reading.paste(*scan, text, cancel).map_err(scan_error)?;
        }
    }

    let examples = reading.examples();
    let wanted = |name: &str| only.as_ref().is_none_or(|only| only.contains(&name));
    let letters: Vec<(&String, &Vec<Place>)> = examples.iter().filter(|(name, _)| wanted(name)).collect();
    if letters.is_empty() {
        return Err(p.bad("no letter of the pages has a name: give `text`, or fonts to compare with"));
    }
    let of = |name: &str| single.get(name).copied().unwrap_or(of_all);
    let choices = beside(letters.len(), "Choosing drawings", |n, cancel| {
        let (name, places) = letters.get(n)?;
        let numbers = of(name);
        let mut choice = drawn::at_start(&reading, name, places, numbers.most.unwrap_or(MOST_AT_START), cancel).ok()?;
        if kind == Kind::Print {
            choice.average = numbers.average.unwrap_or(true);
            let more = numbers.most.unwrap_or(1).saturating_sub(usize::from(choice.average));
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
    let pen = drawn::pen(&reading, &taken, cancel).map_err(scan_error)?;
    let joined = p.bool_or("joined", drawn::joined(&reading))?;
    let meet = if joined { ends::height(&reading, &taken, cancel).map_err(scan_error)? } else { None };
    let hand = Hand { pen, tidy: amount, meet };
    let traced = beside(taken.len(), "Tracing", |n, cancel| {
        let choice = taken.get(n)?;
        Some(outlines(&reading, choice, hand, (x_height, &of(&choice.name).outline), cancel))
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
    let sets = page_work::sets_of(sources.iter().zip(&sums).map(|((_, page, _), sum)| (sum.as_str(), *page, None)));
    // The numbers of single letters go with each of their drawings.
    let own_numbers = |scan: usize| -> Vec<OwnOutline> {
        let Some((size, page)) = reading.size(scan).zip(reading.page(scan)) else { return Vec::new() };
        let lines = reading.lines(scan);
        let mut out = Vec::new();
        for choice in taken.iter().filter(|choice| single.contains_key(choice.name.as_str())) {
            let here = examples.get(&choice.name).is_some_and(|places| places.iter().any(|place| place.0 == scan));
            let numbers = Some(kept_numbers(&of(&choice.name).outline, amount));
            let one = |example: Option<At>| OwnOutline { name: choice.name.clone(), example, numbers, ..OwnOutline::default() };
            out.extend((here && choice.average).then(|| one(None)));
            let places = choice.examples.iter().filter(|place| place.0 == scan);
            let letters = places.filter_map(|place| lines.get(place.1)?.letters.get(place.2));
            out.extend(letters.map(|letter| one(Some(page_work::kept(page.to_scan(letter.bounds.center()), size)))));
        }
        out
    };
    let work = |scan: usize| {
        let outlines = OutlineWork {
            all: kept_numbers(&of_all.outline, amount),
            own: own_numbers(scan),
            x_height: p.opt_f64("xHeight").ok().flatten(),
            not_in_turn: kind == Kind::Handwriting && !options.in_turn,
        };
        let set = sets.get(scan).and_then(Option::as_deref);
        page_work::of(&reading, scan, script, (set, sums.get(scan)?), taken.iter().cloned(), outlines).map(Arc::new)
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
        let pages = sources.iter().enumerate().map(|(scan, (file, page, _))| {
            let lines = reading.lines(scan);
            let letters: usize = lines.iter().map(|line| line.letters.len()).sum();
            json!({"file": file, "page": page, "lines": lines.len(), "letters": letters})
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

/// How handwriting is evened out.
#[derive(Clone, Copy, Debug)]
struct Hand {
    pen: Option<f64>,
    tidy: f64,
    /// The height at which joined letters meet.
    meet: Option<f64>,
}

/// The drawings of one letter with their pictures.
fn outlines(reading: &Reading, choice: &Choice, hand: Hand, (x_height, settings): (f64, &outline::Settings), cancel: &dyn Fn() -> bool) -> Traced {
    let pictures = drawn::draw(reading, choice, hand.pen, &[hand.tidy], cancel).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(pictures.len());
    for mut drawn in pictures {
        if let Some(height) = hand.meet {
            drawn = ends::meet(drawn, height).map_err(|e| e.to_string())?;
        }
        let traced = outline::trace(&drawn.picture, &drawn.scale(x_height), settings, cancel).map_err(|e| e.to_string())?;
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
