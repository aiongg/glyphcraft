//! `--only boxes`: names and boxes of whole pages, each compared with all fonts of the bench, and with none.
//!
//! | Text | What the reading is given |
//! |---|---|
//! | alone | nothing |
//! | six | the first six lines typed; they are not counted |
//! | all | the whole text pasted |
//! | odd | the whole text with one mistake in each line, see [`odd`] |
//! | kept | the lines as a font keeps them, not typed, as `Reading::restore` takes them |
//!
//! Without fonts it is read by three rules, see [`RUNS`]: any neighbours in one piece of ink are one letter; ligatures alone; and
//! ligatures alone, while other letters in one piece are cut apart.
//!
//! A box is right when none of its sides is off by more than [`OFF`] of an x-height. Drawn pages know the true boxes. For a scan they are
//! those of the run with all fonts and the whole text, so that run is not measured there; `as with fonts` compares with it on every page.

use std::path::Path;
use std::time::Instant;

use glyphcraft_geom::{Point, Rect};
use glyphcraft_scan::reading::{Before, Joins, Reading, Said};
use glyphcraft_scan::scripts::{Script, is_ligature};
use glyphcraft_scan::{Kind, Picture};
use image::{Rgb, RgbImage};

use crate::pages::{self, Faces, Known, SETS};

/// In x-heights.
const OFF: f64 = 0.2;
const TEXTS: [&str; 5] = ["alone", "six", "all", "odd", "kept"];
/// What each run is called, its fonts and its rule. The first is the measure for scans.
const RUNS: [(&str, Faces, Joins); 5] = [
    ("Bench", Faces::Bench, Joins::Any),
    ("Bench-cut", Faces::Bench, Joins::Cut),
    ("None", Faces::None, Joins::Any),
    ("None-ligatures", Faces::None, Joins::Ligatures),
    ("None-cut", Faces::None, Joins::Cut),
];
const TYPED: usize = 6;
/// Most boxes that are listed and shown of one run.
const MOST_SHOWN: usize = 60;
const TILE: (u32, u32) = (300, 150);

struct Input {
    name: String,
    kind: Kind,
    script: Script,
    own: Option<&'static str>,
    picture: Picture,
    text: String,
    truth: Option<Vec<Vec<Known>>>,
}

pub fn page(i: usize, out: &Path, fonts: &Path) -> Result<(), String> {
    let s = SETS.get(i).ok_or("no such page")?;
    let page = pages::set(s, fonts)?;
    let kind = if s.by_hand { Kind::Handwriting } else { Kind::Print };
    let input =
        Input { name: s.name.into(), kind, script: s.script, own: Some(s.font), picture: page.picture, text: s.text(), truth: Some(page.lines) };
    run(&input, out, fonts)
}

pub fn scan(path: &Path, out: &Path, fonts: &Path) -> Result<(), String> {
    let (name, kind, script, picture, text) = pages::scanned(path)?;
    run(&Input { name, kind, script, own: None, picture, text, truth: None }, out, fonts)
}

pub fn letters(reading: &Reading) -> Vec<Vec<Known>> {
    let Some(page) = reading.page(0) else { return Vec::new() };
    let place = |b: Rect| {
        let corners = [(b.x0, b.y0), (b.x1, b.y0), (b.x0, b.y1), (b.x1, b.y1)].map(|c| page.to_scan(c.into()));
        corners.iter().fold(Rect::from_points(corners[0], corners[0]), |r, p| r.union_pt(*p))
    };
    reading.lines(0).iter().map(|l| l.letters.iter().map(|x| (x.name.clone(), place(x.bounds), x.space)).collect()).collect()
}

/// The sides of `b` against those of `a`: left, top, right, bottom.
fn sides(a: Rect, b: Rect) -> [f64; 4] {
    [b.x0 - a.x0, b.y0 - a.y0, b.x1 - a.x1, b.y1 - a.y1]
}

pub fn is_same(a: Rect, b: Rect, x: f64) -> bool {
    sides(a, b).iter().all(|v| v.abs() <= OFF * x)
}

pub fn nearest<'a>(found: &'a [&'a Known], place: Rect) -> Option<&'a Known> {
    found.iter().copied().map(|f| (pages::overlap(f.1, place), f)).filter(|f| f.0 > 0.0).max_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1)
}

/// What is wrong with a letter.
struct Wrong {
    line: usize,
    place: usize,
    truth: Known,
    found: Option<Known>,
}

#[derive(Default)]
struct Counted {
    letters: usize,
    names: usize,
    boxes: usize,
    both: usize,
    /// Where the run that stands for the truth of a scan is wrong itself. Counted as wrong, but a ligature of the page that is two
    /// letters there:
    one: usize,
    /// two letters that only touch, apart as they should be, where the truth has one:
    apart: usize,
    /// and counted as right, but two letters that only touch, as one in both.
    stuck: usize,
    wrong: Vec<Wrong>,
}

fn count(found: &[Vec<Known>], truth: &[Vec<Known>], skip: usize, x: f64) -> Counted {
    let all: Vec<&Known> = found.iter().flatten().collect();
    let mut out = Counted::default();
    for (line, letters) in truth.iter().enumerate().skip(skip) {
        for (place, letter) in letters.iter().enumerate() {
            let own = nearest(&all, letter.1);
            let named = own.is_some_and(|own| own.0 == letter.0 && pages::overlap(own.1, letter.1) > 0.5);
            let boxed = own.is_some_and(|own| is_same(letter.1, own.1, x));
            out.letters += 1;
            out.names += usize::from(named);
            out.boxes += usize::from(boxed);
            out.both += usize::from(named && boxed);
            let touching = letter.0.chars().count() > 1 && !is_ligature(&letter.0);
            out.stuck += usize::from(touching && boxed && own.is_some_and(|own| own.0 == letter.0));
            out.apart += usize::from(touching && !boxed && is_apart(&all, letter, x));
            if !boxed {
                out.one += usize::from(own.is_some_and(|own| is_one(own, letters, place, x)));
                out.wrong.push(Wrong { line, place, truth: letter.clone(), found: own.cloned() });
            }
        }
    }
    out
}

/// Whether the ink of a letter of the truth was found as its single characters.
fn is_apart(all: &[&Known], letter: &Known, x: f64) -> bool {
    let inside: Vec<&&Known> = all.iter().filter(|f| letter.1.contains(f.1.center())).collect();
    let union = inside.iter().map(|f| f.1).reduce(|a, b| a.union(b));
    inside.len() > 1 && inside.iter().map(|f| f.0.as_str()).collect::<String>() == letter.0 && union.is_some_and(|u| is_same(letter.1, u, x))
}

/// Whether `own` is a ligature that is the letter `place` of a line of the truth and its neighbours.
pub fn is_one(own: &Known, letters: &[Known], place: usize, x: f64) -> bool {
    let count = own.0.chars().count();
    is_ligature(&own.0)
        && (place.saturating_sub(count - 1)..=place).any(|from| {
            let Some(run) = letters.get(from..from + count) else { return false };
            let Some(all) = run.iter().map(|l| l.1).reduce(|a, b| a.union(b)) else { return false };
            run.iter().map(|l| l.0.as_str()).collect::<String>() == own.0 && is_same(all, own.1, x)
        })
}

/// By turns a letter too many, one too few and a wrong one, at places spread over the lines.
fn odd(text: &str) -> String {
    let change = |(k, line): (usize, &str)| {
        let mut all: Vec<char> = line.chars().collect();
        let places: Vec<usize> = (0..all.len()).filter(|i| all[*i].is_alphabetic()).collect();
        let Some(&at) = places.get((k * 7 + 3) % places.len().max(1)) else { return line.to_string() };
        let other = ['e', 'i', 'n', 'r', 'l'][k % 5];
        match k % 3 {
            0 => all.insert(at, other),
            1 => drop(all.remove(at)),
            _ => all[at] = if all[at] == other { 'o' } else { other },
        }
        all.into_iter().collect()
    };
    text.lines().filter(|l| !l.trim().is_empty()).enumerate().map(change).collect::<Vec<_>>().join("\n")
}

fn given(reading: &Reading, text: &str, which: &str, kept: &Before) -> Result<Reading, String> {
    let mut out = reading.clone();
    match which {
        "six" => {
            for (k, line) in text.lines().map(str::trim).filter(|l| !l.is_empty()).enumerate().take(TYPED) {
                out.type_line(0, k, Some(line));
            }
        }
        "all" => {
            out.paste(0, text, &|| false).map_err(|e| e.to_string())?;
        }
        "odd" => {
            out.paste(0, &odd(text), &|| false).map_err(|e| e.to_string())?;
        }
        "kept" => out.restore(0, kept, &|| false).map_err(|e| e.to_string())?,
        _ => {}
    }
    Ok(out)
}

fn run(input: &Input, out: &Path, fonts: &Path) -> Result<(), String> {
    let read = |faces| -> Result<Reading, String> {
        let mut reading = pages::compared(faces, input.kind, input.script, input.own, fonts);
        reading.add(input.picture.clone(), Default::default(), Default::default(), &|| false).map_err(|e| format!("{}: {e}", input.name))?;
        Ok(reading)
    };
    let with_all = read(Faces::Bench)?;
    let best = given(&with_all, &input.text, "all", &Before::default())?;
    let x = best.x_height();
    let as_best = letters(&best);
    let truth = input.truth.as_ref().unwrap_or(&as_best);
    let line = |(k, l): (usize, &glyphcraft_scan::reading::Line)| {
        (!l.text.is_empty()).then_some(())?;
        Some(Said { at: best.middle(0, k)?, text: l.text.clone(), joined: l.joined.clone() })
    };
    let kept = Before { read: best.lines(0).iter().enumerate().filter_map(line).collect(), ..Before::default() };
    let typed = input.text.lines().filter(|l| !l.trim().is_empty()).count();
    println!(
        "page\t{}\t{} letters\t{} lines\t{typed} typed\tx-height {x:.1} px",
        input.name,
        truth.iter().map(Vec::len).sum::<usize>(),
        best.lines(0).len()
    );

    let file = input.name.replace([' ', ','], "-");
    let mut shown: Vec<(String, Vec<Vec<Known>>)> = Vec::new();
    let mut plain = with_all.clone();
    let mut with = Faces::Bench;
    for (faces, which_faces, joins) in RUNS {
        let begun = Instant::now();
        if which_faces != with {
            (plain, with) = (read(which_faces)?, which_faces);
        }
        plain.set_joins(joins);
        let reading_took = begun.elapsed().as_secs_f64();
        // Without typed text, and with lines that are kept, the rule changes nothing.
        for which in TEXTS.into_iter().filter(|t| joins == Joins::Any || matches!(*t, "six" | "all" | "odd")) {
            let begun = Instant::now();
            let reading = given(&plain, &input.text, which, &kept)?;
            let took = begun.elapsed().as_secs_f64();
            if input.kind == Kind::Handwriting {
                let (ink, drawn) = (reading.has_joined_ink(0), glyphcraft_scan::drawn::joined(&reading));
                println!("joined\t{}\t{faces}\t{which}\tink {ink}\tdrawn {drawn}", input.name);
            }
            let found = letters(&reading);
            let skip = if which == "six" { TYPED } else { 0 };
            let (right, same) = (count(&found, truth, skip, x), count(&found, &as_best, skip, x));
            let share = |n: usize, of: usize| 100.0 * n as f64 / of.max(1) as f64;
            let missing: usize = reading.lines(0).iter().map(|l| l.missing.len()).sum();
            println!(
                "run\t{}\t{faces}\t{which}\t{}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{missing}\t{reading_took:.1}\t{took:.1}\t{}\t{}\t{}\t{}",
                input.name,
                right.letters,
                share(right.names, right.letters),
                share(right.boxes, right.letters),
                share(right.both, right.letters),
                share(same.boxes, same.letters),
                right.one,
                right.apart,
                right.stuck,
                reading.cut_apart(0).len(),
            );
            if which == "all" || which == "odd" {
                cuts(&reading, &format!("{file}-{faces}-{which}").to_lowercase(), &found, truth, input, out, x)?;
            }
            if which == "all" || which == "kept" {
                let title = format!("{file}-{faces}-{which}").to_lowercase();
                list(&title, &right.wrong, truth, x);
                if !right.wrong.is_empty() {
                    sheet(&input.picture, &right.wrong, &found, x).save(out.join(format!("wrong-{title}.png"))).map_err(|e| e.to_string())?;
                }
                shown.push((title, found));
            }
        }
    }
    if input.name.starts_with("n17") {
        each(truth, &shown, x);
    }
    Ok(())
}

fn list(title: &str, wrong: &[Wrong], truth: &[Vec<Known>], x: f64) {
    for (n, w) in wrong.iter().enumerate().take(MOST_SHOWN) {
        let text: String =
            truth.get(w.line).into_iter().flatten().enumerate().map(|(k, l)| if k == w.place { format!("[{}]", l.0) } else { l.0.clone() }).collect();
        let found = w
            .found
            .as_ref()
            .map_or_else(|| "nothing".to_string(), |f| format!("{} off {}", f.0, sides(w.truth.1, f.1).map(|v| format!("{:+.2}", v / x)).join(" ")));
        println!("wrong\t{title}\t{n}\tline {}\t{text}\t{found}", w.line + 1);
    }
}

/// The pieces that were cut: for each the letters on both sides, and how many of them have the box of the truth. In the picture
/// the piece is green.
fn cuts(reading: &Reading, title: &str, found: &[Vec<Known>], truth: &[Vec<Known>], input: &Input, out: &Path, x: f64) -> Result<(), String> {
    let Some(page) = reading.page(0) else { return Ok(()) };
    let all: Vec<&Known> = found.iter().flatten().collect();
    let mut shown = Vec::new();
    let told = |v: Option<f64>| v.map_or_else(|| "-".to_string(), |v| format!("{v:.3}"));
    for (n, cut) in reading.cut_apart(0).iter().enumerate() {
        let (p, q) = (page.to_scan(cut.bounds.origin()), page.to_scan(Point::new(cut.bounds.x1, cut.bounds.y1)));
        let place = Rect::from_points(p, q);
        let inside = |k: &&Known| place.inflate(1.0, 1.0).contains(k.1.center());
        let own: Vec<&Known> = truth.iter().flatten().filter(inside).collect();
        let right = own.iter().filter(|t| nearest(&all, t.1).is_some_and(|f| f.0 == t.0 && is_same(t.1, f.1, x))).count();
        let names: String = own.iter().map(|t| t.0.as_str()).collect();
        println!(
            "cut\t{title}\t{n}\tline {}\t{}|{}\t{}\t{}\ttruth {names}: {right} of {} right",
            cut.line + 1,
            cut.letters[0],
            cut.letters[1],
            told(cut.unlike[0]),
            told(cut.unlike[1]),
            own.len()
        );
        shown.push(Wrong { line: cut.line, place: 0, truth: (cut.letters.concat(), place, false), found: None });
    }
    if shown.is_empty() {
        return Ok(());
    }
    sheet(&input.picture, &shown, found, x).save(out.join(format!("cut-{title}.png"))).map_err(|e| e.to_string())
}

/// The first two lines, letter by letter.
fn each(truth: &[Vec<Known>], shown: &[(String, Vec<Vec<Known>>)], x: f64) {
    for (line, letters) in truth.iter().enumerate().take(2) {
        for (title, found) in shown {
            let all: Vec<&Known> = found.iter().flatten().collect();
            let told = letters.iter().map(|letter| match nearest(&all, letter.1) {
                Some(own) if is_same(letter.1, own.1, x) && own.0 == letter.0 => letter.0.clone(),
                Some(own) if is_same(letter.1, own.1, x) => format!("{}={}", letter.0, own.0),
                Some(own) => format!("{}#{}({})", letter.0, own.0, sides(letter.1, own.1).map(|v| format!("{:+.1}", v / x)).join(",")),
                None => format!("{}#-", letter.0),
            });
            println!("each\tline {}\t{title}\t{}", line + 1, told.collect::<Vec<_>>().join(" "));
        }
    }
}

/// The wrong boxes in the order of the list: the true one green, all that were found red.
fn sheet(picture: &Picture, wrong: &[Wrong], found: &[Vec<Known>], x: f64) -> RgbImage {
    const ACROSS: usize = 5;
    let wrong = &wrong[..wrong.len().min(MOST_SHOWN)];
    let mut out = RgbImage::from_pixel(TILE.0 * ACROSS as u32, TILE.1 * wrong.len().div_ceil(ACROSS) as u32, Rgb([255, 255, 255]));
    let zoom = f64::from(TILE.1) / (4.0 * x);
    let (w, h) = (f64::from(picture.width()), f64::from(picture.height()));
    for (n, one) in wrong.iter().enumerate() {
        let (left, top) = ((n % ACROSS) as u32 * TILE.0, (n / ACROSS) as u32 * TILE.1);
        let middle = one.truth.1.center();
        let corner = Point::new(middle.x - f64::from(TILE.0) / 2.0 / zoom, middle.y - f64::from(TILE.1) / 2.0 / zoom);
        for v in 0..TILE.1 {
            for u in 0..TILE.0 {
                let (px, py) = (corner.x + f64::from(u) / zoom, corner.y + f64::from(v) / zoom);
                let inside = px >= 0.0 && py >= 0.0 && px < w && py < h;
                let ink = if inside { picture.ink()[py as usize * picture.width() as usize + px as usize] } else { 0 };
                let edge = u == 0 || v == 0;
                out.put_pixel(left + u, top + v, if edge { Rgb([190, 190, 190]) } else { Rgb([255 - ink; 3]) });
            }
        }
        let mut frame = |b: Rect, color: [u8; 3], wide: i64| {
            let at = |p: Point| (((p.x - corner.x) * zoom) as i64, ((p.y - corner.y) * zoom) as i64);
            let ((x0, y0), (x1, y1)) = (at(b.origin()), at(Point::new(b.x1, b.y1)));
            for v in y0..=y1 {
                for u in x0..=x1 {
                    let border = u - x0 < wide || x1 - u < wide || v - y0 < wide || y1 - v < wide;
                    if border && u >= 0 && v >= 0 && u < i64::from(TILE.0) && v < i64::from(TILE.1) {
                        out.put_pixel(left + u as u32, top + v as u32, Rgb(color));
                    }
                }
            }
        };
        frame(one.truth.1.inflate(3.0 / zoom, 3.0 / zoom), [0, 150, 60], 2);
        for other in found.iter().flatten().filter(|f| (f.1.center() - middle).hypot() < 6.0 * x) {
            frame(other.1, [220, 20, 20], 1);
        }
    }
    out
}
