//! What a person changes on a page that was read: lines typed one after the other, letters
//! repaired, other settings, text pasted in other forms, a second page; and the letters cut out,
//! averaged, tidied and traced. Each change says what it did and how long it took.

use std::path::Path;
use std::time::Instant;

use glyphcraft_geom::Point;
use glyphcraft_scan::Kind;
use glyphcraft_scan::average::{Example, MAX_PRINTS, average, order};
use glyphcraft_scan::outline::{Scale, Settings, trace};
use glyphcraft_scan::reading::{Change, Cut, Letter, Reading, Repair, Side};
use glyphcraft_scan::tidy::{pen, tidy};
use glyphcraft_scan::{Picture, page};

use crate::pages::{self, PLAIN, Set, score, set};
use crate::sheet;

const GO_ON: &dyn Fn() -> bool = &|| false;

fn ms(begun: Instant) -> f64 {
    begun.elapsed().as_secs_f64() * 1000.0
}

/// Letter `k` of a line and the letters of that line.
fn letter(r: &Reading, line: usize, k: usize) -> Option<(Letter, usize)> {
    let lines = r.lines(0);
    let letters = &lines.get(line)?.letters;
    Some((letters.get(k)?.clone(), letters.len()))
}

fn at(r: &Reading, p: Point) -> Point {
    r.page(0).map_or(p, |page| page.to_scan(p))
}

/// One repair of a letter of the ninth line.
fn repaired(r: &Reading, title: &str, k: usize, change: impl Fn(&Letter) -> Change) -> Option<Reading> {
    let (before, n) = letter(r, 8, k)?;
    let mut next = r.clone();
    let begun = Instant::now();
    let done = next.repair(0, Repair::new(at(r, before.bounds.center()), change(&before)), GO_ON);
    let took = ms(begun);
    let line = next.lines(0).get(8)?.clone();
    println!("    {title} at {:?}: {done:?}, {n} letters, then {}: {}   {took:.0} ms", before.name, line.letters.len(), line.text);
    Some(next)
}

/// A page of about 1,000 letters, alone on the machine.
pub fn changes(fonts: &Path) -> Result<(), String> {
    let s = Set { name: "changes", lines: 27, ..PLAIN };
    let page = set(&s, fonts)?;
    let text = s.text();
    let mut r = Reading::new(Kind::Print);
    let begun = Instant::now();
    r.add(page.picture.clone(), Default::default(), Default::default(), GO_ON).map_err(|e| e.to_string())?;
    println!("changes on a page of {} letters, read in {:.0} ms", page.lines.iter().map(Vec::len).sum::<usize>(), ms(begun));
    let empty = r.clone();

    let mut times = Vec::new();
    for (i, line) in text.lines().enumerate().take(9) {
        let begun = Instant::now();
        r.type_line(0, i, Some(line), GO_ON).map_err(|e| e.to_string())?;
        times.push(format!("{:.0}", ms(begun)));
    }
    println!("    typed lines 1 to 9: {} ms: {}", times.join(" "), score(&r, &page.lines, 0..9).short());
    let begun = Instant::now();
    let mut back = r.clone();
    back.type_line(0, 7, None, GO_ON).map_err(|e| e.to_string())?;
    println!("    the last taken back: {:.0} ms, {} lines typed", ms(begun), back.lines(0).iter().filter(|l| l.typed.is_some()).count());

    println!("    line 9 as read: {}", r.lines(0).get(8).map(|l| l.text.clone()).unwrap_or_default());
    repaired(&r, "split", 2, |_| Change::Split(None));
    repaired(&r, "split at a place", 2, |l| Change::Split(Some(at(&r, Point::new(l.bounds.x0 + 0.3 * l.bounds.width(), l.bounds.center().y)))));
    repaired(&r, "joined with the next", 0, |_| Change::JoinNext);
    repaired(&r, "no letter", 1, |_| Change::NotALetter);
    repaired(&r, "right side dragged in", 0, |l| {
        Change::Drag(Side::Right, at(&r, Point::new(l.bounds.x0 + 0.5 * l.bounds.width(), l.bounds.center().y)))
    });
    repaired(&r, "right side dragged out", 0, |l| {
        Change::Drag(Side::Right, at(&r, Point::new(l.bounds.x1 + 0.9 * l.bounds.width(), l.bounds.center().y)))
    });
    let named = repaired(&r, "named Q", 0, |_| Change::Name("Q".into())).ok_or("no line to repair")?;
    let split = repaired(&named, "then split", 4, |_| Change::Split(None)).ok_or("no line to repair")?;

    // A letter taken away and put back by a box, without a name and with one.
    let gone = repaired(&split, "no letter", 6, |_| Change::NotALetter).ok_or("no line to repair")?;
    let (lost, _) = letter(&split, 8, 6).ok_or("no line to repair")?;
    let corners = lost.bounds.inset(3.0);
    let mut split = gone;
    for (title, name) in [("a box", None), ("a box named R", Some("R".to_string()))] {
        let mut next = split.clone();
        let begun = Instant::now();
        let change = Change::Add(at(&next, Point::new(corners.x1, corners.y1)), name.clone());
        let done = next.repair(0, Repair::new(at(&next, corners.origin()), change), GO_ON);
        println!("    {title}: {done:?}, line 9: {}   {:.0} ms", next.lines(0).get(8).map(|l| l.text.clone()).unwrap_or_default(), ms(begun));
        if name.is_some() {
            split = next;
        }
    }

    let (page_was, ink_was) = split.settings(0).ok_or("no page")?;
    for (title, p, i) in [
        ("angle 1 degree", page::Settings { angle: Some(1.0), ..page_was }, ink_was),
        ("threshold 55 %", page_was, glyphcraft_scan::ink::Settings { threshold: Some(0.55), ..ink_was }),
    ] {
        let mut next = split.clone();
        let begun = Instant::now();
        next.set(0, p, i, GO_ON).map_err(|e| e.to_string())?;
        let lines = next.lines(0);
        println!(
            "    {title}: {:.0} ms, {} lines typed, {} repairs, line 9: {}   {}",
            ms(begun),
            lines.iter().filter(|l| l.typed.is_some()).count(),
            next.repairs(0).len(),
            lines.get(8).map(|l| l.text.clone()).unwrap_or_default(),
            score(&next, &page.lines, 0..9).short()
        );
    }

    let all: Vec<&str> = text.lines().collect();
    let running = all.join(" ");
    let without = all.iter().enumerate().filter(|(i, _)| *i != 4 && *i != 15).map(|(_, l)| *l).collect::<Vec<_>>().join("\n");
    let more = format!("THE PAPER MILL\n{}\nPrinted by nobody", all.join("\n"));
    let wrong = text.replace("window", "windw").replace("presses, by 1902", "presses by 1902 ,").replace("Friday", "Fridaay");
    for (title, pasted) in [
        ("pasted", &text),
        ("pasted as running text", &running),
        ("pasted without two lines", &without),
        ("pasted with two lines more", &more),
        ("pasted with typing errors", &wrong),
    ] {
        let mut next = empty.clone();
        let begun = Instant::now();
        let taken = next.paste(0, pasted, GO_ON).map_err(|e| e.to_string())?;
        let missing: Vec<String> = next.lines(0).iter().flat_map(|l| l.missing.clone()).collect();
        println!(
            "    {title}: {taken} lines, without ink {missing:?}, {}   {:.0} ms",
            score(&next, &page.lines, 0..page.lines.len()).short(),
            ms(begun)
        );
    }

    // One more line on a page with all of its text.
    let mut full = empty.clone();
    full.paste(0, &text, GO_ON).map_err(|e| e.to_string())?;
    let begun = Instant::now();
    full.type_line(0, 20, Some("and no two agree. Yet"), GO_ON).map_err(|e| e.to_string())?;
    println!("    another text for line 21 of the whole page: {:.0} ms", ms(begun));
    let begun = Instant::now();
    full.repair(0, Repair::new(full.middle(0, 3).ok_or("no line")?, Change::NotALetter), GO_ON).map_err(|e| e.to_string())?;
    println!("    the first repair there: {:.0} ms", ms(begun));
    let begun = Instant::now();
    full.repair(0, Repair::new(full.middle(0, 5).ok_or("no line")?, Change::NotALetter), GO_ON).map_err(|e| e.to_string())?;
    println!("    the second: {:.0} ms", ms(begun));
    let (mut made, mut longest) = (0, 0.0f64);
    for (line, k) in (0..27).flat_map(|line| [(line, 4), (line, 11)]) {
        let Some((letter, _)) = letter(&full, line, k) else { continue };
        let change = match made % 4 {
            0 => Change::Split(None),
            1 => Change::JoinNext,
            2 => Change::Name("Q".into()),
            _ => Change::NotALetter,
        };
        let repair = Repair::new(at(&full, letter.bounds.center()), change);
        let begun = Instant::now();
        made += usize::from(full.repair(0, repair, GO_ON).map_err(|e| e.to_string())?);
        longest = longest.max(ms(begun));
    }
    println!("    {} repairs there: the longest {longest:.0} ms", full.repairs(0).len());
    let begun = Instant::now();
    full.type_line(0, 20, Some("and no two agree. It"), GO_ON).map_err(|e| e.to_string())?;
    println!("    another text for line 21 after them: {:.0} ms", ms(begun));
    Ok(())
}

/// Pages without letters or damaged: an error or a reading, in bounded time.
pub fn damaged() -> Result<(), String> {
    let noise = |x: u32, y: u32| (x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77)).wrapping_mul(0xc2b2_ae3d) >> 24;
    type Ink<'a> = &'a dyn Fn(u32, u32) -> u32;
    let pages: [(&str, u32, u32, Ink); 9] = [
        ("one pixel", 1, 1, &|_, _| 255),
        ("one row", 20_000, 1, &|x, _| x % 256),
        ("white", 2500, 2500, &|_, _| 0),
        ("black", 2500, 2500, &|_, _| 255),
        ("noise", 900, 900, &noise),
        ("specks", 2500, 2500, &|x, y| if x % 7 < 3 && y % 7 < 3 { 255 } else { 0 }),
        ("bars", 2500, 2500, &|x, _| if x % 12 < 5 { 230 } else { 10 }),
        ("rules", 2500, 2500, &|_, y| if y % 40 < 9 { 230 } else { 10 }),
        ("blocks", 2500, 2500, &|x, y| if x % 40 < 30 && y % 90 < 35 && noise(x / 40, y / 90) > 40 { 240 } else { 0 }),
    ];
    let empty = Reading::new(Kind::Print);
    for (name, w, h, ink) in pages {
        let picture = Picture::new(w, h, (0..h).flat_map(|y| (0..w).map(move |x| ink(x, y) as u8)).collect()).map_err(|e| e.to_string())?;
        let mut r = empty.clone();
        let begun = Instant::now();
        let done = r.add(picture, Default::default(), Default::default(), GO_ON);
        let letters: usize = r.lines(0).iter().map(|l| l.letters.len()).sum();
        let read = ms(begun);
        let begun = Instant::now();
        let typed = r.type_line(0, 0, Some(&"Every letter stands ".repeat(200)), GO_ON);
        println!("    {name}: {done:?}, {} lines, {letters} letters, {read:.0} ms; a line typed in {:.0} ms: {typed:?}", r.lines(0).len(), ms(begun));
    }
    Ok(())
}

/// The outlines of some letters of a page with all of its text: of print the average, of
/// handwriting four examples as written, tidied by 75 % and by 100 %.
pub fn letters(path: &Path, out: &Path, fonts: &Path) -> Result<(), String> {
    let (name, mut r, text, _) = pages::open(path)?;
    r.paste(0, &text, GO_ON).map_err(|e| e.to_string())?;
    let x = r.x_height();
    let font = fonts.join("inter/Inter-Regular.ttf");
    let all = r.examples();
    let cuts = |name: &str| -> Vec<Cut> { all.get(name).into_iter().flatten().take(MAX_PRINTS).filter_map(|&at| r.cut(at, x).ok()).collect() };
    let examples = |cuts: &'_ [Cut]| -> Vec<Example<'static>> {
        cuts.iter().map(|c| Example { picture: Box::leak(Box::new(c.picture.clone())), anchor: c.anchor, cut: c.cut }).collect()
    };
    for mark in ["’", "-", "."] {
        let own = cuts(mark);
        if let Some(c) = own.first() {
            average(&examples(&own), c.type_px, GO_ON).map_err(|e| format!("{mark}: {e}"))?;
        }
    }
    let mut names: Vec<(&String, usize)> = all.iter().map(|(n, p)| (n, p.len())).filter(|(n, _)| n.chars().all(char::is_alphabetic)).collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.1));
    let hand = r.kind() == Kind::Handwriting;
    if !hand {
        names.truncate(6);
    }
    let mut widths = Vec::new();
    for (n, _) in &names {
        let own = cuts(n);
        let type_px = own.first().map_or(1.0, |c| c.type_px);
        widths.extend(pen(&examples(&own), type_px).map_err(|e| e.to_string())?);
    }
    widths.sort_by(f64::total_cmp);
    let usual = widths.get(widths.len() / 2).copied();
    let tile = |title: &str, picture: &Picture, type_px: f64, origin: Point| -> Result<image::RgbImage, String> {
        let scale = Scale { type_px, type_units: 700.0, origin };
        let outline = trace(picture, &scale, &Settings::default(), GO_ON).map_err(|e| e.to_string())?;
        let nodes: usize = outline.paths.iter().map(|p| p.segments().count()).sum();
        sheet::tile(&font, title, &format!("{nodes} nodes"), picture, &scale, &outline.paths, &[])
    };
    let mut rows = Vec::new();
    let mut averaging = 0.0f64;
    let begun = Instant::now();
    for (n, count) in names.iter().take(6) {
        let own = cuts(n);
        let Some(type_px) = own.first().map(|c| c.type_px) else { continue };
        let own = examples(&own);
        if !hand {
            let begun = Instant::now();
            let a = average(&own, type_px, GO_ON).map_err(|e| e.to_string())?;
            averaging = averaging.max(ms(begun));
            let one = a.best_first().first().and_then(|&i| own.get(i)).ok_or("no example")?;
            let used = a.used.iter().filter(|u| **u).count();
            rows.push(sheet::beside(&[
                tile(&format!("{n}: best of {count}"), one.picture, type_px, one.anchor)?,
                tile(&format!("{n}: {used} averaged"), &a.picture, a.type_px, a.anchor)?,
            ]));
            continue;
        }
        let best = order(&own, type_px, r.kind(), GO_ON).map_err(|e| e.to_string())?;
        let chosen: Vec<Example> = best.into_iter().take(4).filter_map(|i| own.get(i).copied()).collect();
        for (amount, title) in [(0.0, "as written"), (0.75, "75 %"), (1.0, "100 %")] {
            let tidied = tidy(&chosen, type_px, usual, &[amount], GO_ON).map_err(|e| e.to_string())?;
            let tiles = tidied.iter().map(|t| tile(&format!("{n} {title}"), &t.picture, t.type_px, t.anchor)).collect::<Result<Vec<_>, _>>()?;
            rows.push(sheet::beside(&tiles));
        }
    }
    println!(
        "letters of {name}: {} names, x-height {x:.1} px, pen {:.3} of the type height, slowest average {averaging:.0} ms, all in {:.0} ms",
        names.len(),
        usual.unwrap_or(0.0),
        ms(begun)
    );
    sheet::below(&rows).save(out.join(format!("letters-{name}.png"))).map_err(|e| e.to_string())
}
