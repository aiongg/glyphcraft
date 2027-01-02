//! Whole pages: set from a font as an old print or a photo, with every letter's name and place
//! known, read by `glyphcraft_scan::reading` and compared; and scans from a folder with the text
//! typed by a person beside them.

use std::path::{Path, PathBuf};
use std::time::Instant;

use glyphcraft_geom::{Point, Rect, Shape};
use glyphcraft_scan::reading::{Change, DOUBTFUL, Reading, Repair};
use glyphcraft_scan::scripts::Script;
use glyphcraft_scan::{Kind, Picture};
use image::{Rgb, RgbImage};

use crate::draw::{Face, Noise, Random, blur, cover, flatten};

/// The fonts pages are compared with: some of those that ship with the app.
const FONTS: [&str; 26] = [
    "source-serif-4/SourceSerif4-Regular.ttf",
    "source-serif-4/SourceSerif4-It.ttf",
    "source-serif-4/SourceSerif4-Bold.ttf",
    "liberation-serif/LiberationSerif-Regular.ttf",
    "liberation-serif/LiberationSerif-Italic.ttf",
    "liberation-serif/LiberationSerif-Bold.ttf",
    "merriweather/Merriweather-Regular.ttf",
    "merriweather/Merriweather-Italic.ttf",
    "merriweather/Merriweather-Bold.ttf",
    "caladea/Caladea-Regular.ttf",
    "caladea/Caladea-Italic.ttf",
    "caladea/Caladea-Bold.ttf",
    "playfair-display/PlayfairDisplay.ttf",
    "playfair-display/PlayfairDisplay-Italic.ttf",
    "inter/Inter-Regular.ttf",
    "source-sans-3/SourceSans3-Regular.ttf",
    "lato/Lato-Regular.ttf",
    "open-sans/OpenSans-Regular.ttf",
    "liberation-sans/LiberationSans-Regular.ttf",
    "liberation-sans/LiberationSans-Bold.ttf",
    "liberation-mono/LiberationMono-Regular.ttf",
    "carlito/Carlito-Regular.ttf",
    "roboto/Roboto-Regular.ttf",
    "poppins/Poppins-Regular.ttf",
    "lxgw-wenkai-lite/LXGWWenKaiLite-Regular.ttf",
    "noto-sans-hebrew/NotoSansHebrew-Regular.ttf",
];

/// Those that a release of the app embeds.
const RELEASE: [&str; 2] = ["source-sans-3/SourceSans3-Regular.ttf", "source-sans-3/SourceSans3-Semibold.ttf"];

/// The fonts a page is compared with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faces {
    Bench,
    Release,
    None,
}

/// Written for this bench.
const TEXT: &str = "The printer lifts the last sheet from the press\n\
    and holds it to the window. Every letter stands\n\
    a little deeper on the left, where the packing\n\
    was thick. He files the page with 47 others and\n\
    begins again, for the job is due on Friday.\n\
    Quick hands sort the type back into its case:\n\
    first the narrow ones, i and l and f, then the\n\
    wide M and W. A broken g is thrown away, a new\n\
    one cast before noon. In 1836 the shop had nine\n\
    presses, by 1902 only three; the others went to\n\
    a dealer in Bristol who sold them for scrap.\n\
    Nobody kept a list of the matrices. Six boxes\n\
    turned up under the stairs, wrapped in proofs\n\
    of a hymn book, and just one box was complete.\n\
    What remains is paper. Hold a page against the\n\
    light, and the jagged edges show how much ink\n\
    the vellum took; measure ten of the same letter\n\
    and no two agree. Yet the eye reads one shape.\n\
    Zinc plates, oak drawers, lye and turpentine:\n\
    the smell stays in the room for years. Kept dry\n\
    and flat, the sheets will outlast their makers,\n\
    and Vera Pym, aged 58, still finds new ones.";

const HEBREW: &str = "הדפוס הישן עומד בקצה הרחוב מאחורי השוק\n\
    בכל בוקר פותח הסבא את הדלת ומדליק אור\n\
    האותיות שוכבות בתיבות עץ לפי הסדר שלהן\n\
    אלף גדולה נשברה בחורף ואיש לא תיקן אותה\n\
    הנער סופר את הגיליונות ומניח אותם בצד\n\
    שלושים דפים נדפסו היום ועוד עשרה מחר\n\
    ריח הצבע נשאר בחדר גם אחרי שנים רבות\n\
    מי שקורא לאט רואה כל קו וכל כתם קטן\n\
    הנייר דק מאוד ולכן צריך ידיים שקטות\n\
    בסוף היום הם סוגרים ושותים תה עם נענע";

#[derive(Clone, Copy)]
pub struct Set {
    pub name: &'static str,
    pub font: &'static str,
    pub text: &'static str,
    /// Lines on the page; the text begins again where it is shorter.
    pub lines: usize,
    pub script: Script,
    /// The x-height in pixels.
    pub x: f64,
    /// Degrees the page lies turned.
    pub turned: f64,
    /// Degrees the camera looks from the side and from below.
    pub tilt: (f64, f64),
    /// Darkness of the darkest corner.
    pub shade: f64,
    /// Every letter drawn a little differently, as by hand.
    pub by_hand: bool,
    /// Columns side by side, and a line in large type over all of them.
    pub columns: usize,
    pub headline: Option<&'static str>,
}

pub const PLAIN: Set = Set {
    name: "print",
    font: FONTS[0],
    text: TEXT,
    lines: 22,
    script: Script::Latin,
    x: 30.0,
    turned: 0.7,
    tilt: (0.0, 0.0),
    shade: 0.12,
    by_hand: false,
    columns: 1,
    headline: None,
};

/// The gap between columns, and the size of the headline beside the text.
const GUTTER: f64 = 2.4;
const HEADLINE: f64 = 1.8;

pub const SETS: [Set; 10] = [
    PLAIN,
    Set { name: "small print", font: "merriweather/Merriweather-Regular.ttf", x: 15.0, turned: -1.3, ..PLAIN },
    Set { name: "photo", font: "caladea/Caladea-Regular.ttf", turned: 2.0, tilt: (14.0, 18.0), shade: 0.45, ..PLAIN },
    Set { name: "photo, steep", font: "liberation-serif/LiberationSerif-Regular.ttf", turned: -4.0, tilt: (-24.0, 28.0), shade: 0.5, ..PLAIN },
    Set { name: "by hand", font: "lxgw-wenkai-lite/LXGWWenKaiLite-Regular.ttf", turned: 0.4, by_hand: true, ..PLAIN },
    Set { name: "right to left", font: "noto-sans-hebrew/NotoSansHebrew-Regular.ttf", text: HEBREW, lines: 10, script: Script::Hebrew, ..PLAIN },
    Set { name: "two columns", font: "liberation-serif/LiberationSerif-Regular.ttf", x: 20.0, columns: 2, ..PLAIN },
    Set {
        name: "headline",
        font: "caladea/Caladea-Regular.ttf",
        x: 20.0,
        turned: -1.0,
        columns: 2,
        headline: Some("The last printer of Bristol"),
        ..PLAIN
    },
    Set {
        name: "three columns",
        font: "caladea/Caladea-Regular.ttf",
        x: 20.0,
        turned: -1.0,
        columns: 3,
        headline: Some("The last printer of Bristol"),
        ..PLAIN
    },
    Set {
        name: "columns, right to left",
        font: "noto-sans-hebrew/NotoSansHebrew-Regular.ttf",
        text: HEBREW,
        lines: 20,
        script: Script::Hebrew,
        x: 20.0,
        columns: 2,
        headline: Some("הדפוס הישן בקצה הרחוב"),
        ..PLAIN
    },
];

const LIGATURES: [(&str, char); 5] = [("ffi", '\u{fb03}'), ("ffl", '\u{fb04}'), ("ff", '\u{fb00}'), ("fi", '\u{fb01}'), ("fl", '\u{fb02}')];

/// A letter that is known: its name, its box in the picture, a space on its left.
pub type Known = (String, Rect, bool);

/// A page as it was set: the picture, and each line's letters.
pub struct Page {
    pub picture: Picture,
    pub lines: Vec<Vec<Known>>,
}

fn right_to_left(c: char) -> bool {
    ('\u{590}'..='\u{8ff}').contains(&c)
}

pub fn set(s: &Set, fonts: &Path) -> Result<Page, String> {
    let face = Face::open(&fonts.join(s.font))?;
    let measure = face.letter(s.script.measure(), 1.0).ok_or("no letter to measure")?.0;
    let x_units = measure.iter().map(|p| p.bounding_box().y1).fold(0.0, f64::max);
    let scale = s.x / x_units;
    let mut r = Random(s.name.bytes().map(u64::from).sum::<u64>() * 31 + 5);
    let leading = 2.35 * s.x * if s.script == Script::Hebrew { 0.8 } else { 1.0 };
    let space = 0.55 * s.x;
    // Letters with their place on the flat page, x from the left margin.
    let mut placed: Vec<Vec<(String, Vec<Vec<Point>>, bool)>> = Vec::new();
    let mut widest = 0.0f64;
    let tremble = 0.010 * s.x;
    let columns = s.columns.max(1);
    let rows = s.lines.div_ceil(columns);
    let head = if s.headline.is_some() { 1.0 } else { 0.0 };
    let (own_scale, own_space) = (scale, space);
    for (i, line) in s.text().lines().enumerate() {
        let headline = i == 0 && s.headline.is_some();
        let i = i.saturating_sub(usize::from(s.headline.is_some()));
        let larger = if headline { HEADLINE } else { 1.0 };
        let (scale, space) = (own_scale * larger, own_space * larger);
        let base = if headline { 1.4 * leading } else { ((i % rows) as f64 + 1.0 + 1.6 * head) * leading };
        let line: String = if line.chars().any(right_to_left) { line.chars().rev().collect() } else { line.to_string() };
        let mut at = 0.0;
        let mut out = Vec::new();
        let mut rest = line.as_str();
        let mut after_space = false;
        while let Some(c) = rest.chars().next() {
            if c == ' ' {
                at += space * (0.9 + 0.2 * r.next()) * if s.by_hand { 1.5 } else { 1.0 };
                rest = &rest[1..];
                after_space = true;
                continue;
            }
            let ligature = LIGATURES.iter().filter(|_| !s.by_hand).find(|(text, c)| rest.starts_with(text) && face.letter(*c, scale).is_some());
            let (name, c) = ligature.map_or((c.to_string(), c), |(t, c)| (t.to_string(), *c));
            rest = &rest[name.len()..];
            let (paths, advance) = face.letter(c, scale).ok_or_else(|| format!("{} lacks {c}", s.font))?;
            let mut polygons = flatten(&paths, 0.1);
            let hand = |r: &mut Random, size: f64| if s.by_hand { (r.next() - 0.5) * size } else { 0.0 };
            let (turn, grow, lift, lean) = (hand(&mut r, 0.10), 1.0 + hand(&mut r, 0.12), hand(&mut r, 0.10 * s.x), hand(&mut r, 0.12));
            let gap = if s.by_hand { 0.18 * s.x * (0.6 + r.next()) } else { 0.0 };
            let (dx, dy) = (Noise::new(&mut r, 200, 200, 0.12 * s.x), Noise::new(&mut r, 200, 200, 0.12 * s.x));
            for p in &mut polygons {
                let mut fine = Vec::new();
                for (a, b) in p.iter().zip(p.iter().cycle().skip(1)) {
                    let n = ((*b - *a).hypot() / 1.5).ceil().max(1.0) as usize;
                    fine.extend((0..n).map(|k| *a + (*b - *a) * (k as f64 / n as f64)));
                }
                for q in &mut fine {
                    let (x, y) = (q.x * grow + lean * q.y - turn * q.y, q.y * grow + turn * q.x + lift);
                    let (u, v) = (q.x + 40.0, q.y + 60.0);
                    *q = Point::new(at + x + tremble * dx.at(u, v), base - y + tremble * dy.at(u, v));
                }
                *p = fine;
            }
            if !polygons.is_empty() {
                out.push((name, polygons, std::mem::take(&mut after_space)));
            }
            at += advance * grow + gap;
        }
        if !headline {
            widest = widest.max(at);
        }
        placed.push(out);
    }
    let leftward = s.script == Script::Hebrew;
    let margin = 3.0 * s.x;
    let across = widest * columns as f64 + GUTTER * s.x * (columns - 1) as f64;
    let (w, h) = (across + 2.0 * margin, (rows as f64 + 1.0 + 1.6 * head) * leading + 2.0 * margin);
    // A camera over the middle of the page.
    let (turned, side, below) = (s.turned.to_radians(), s.tilt.0.to_radians(), s.tilt.1.to_radians());
    let away = 1.9 * w.max(h);
    let project = |p: Point| {
        let (x, y) = (p.x + margin - w / 2.0, p.y + margin - h / 2.0);
        let (x, y) = (x * turned.cos() - y * turned.sin(), x * turned.sin() + y * turned.cos());
        let (x, z) = (x * side.cos(), x * side.sin());
        let (y, z) = (y * below.cos() - z * below.sin(), y * below.sin() + z * below.cos());
        Point::new(x * away / (away + z) + w / 2.0, y * away / (away + z) + h / 2.0)
    };
    let (wu, hu) = (w.ceil() as usize, h.ceil() as usize);
    let mut layer = vec![0.0f32; wu * hu];
    let mut lines = Vec::new();
    for (i, words) in placed.into_iter().enumerate() {
        // Right-to-left lines end at the left: they are set to the right margin.
        let own = words.iter().flat_map(|w| w.1.iter().flatten()).map(|p| p.x).fold(0.0, f64::max);
        let column = i.saturating_sub(usize::from(s.headline.is_some())) / rows;
        let column = if leftward { columns - 1 - column.min(columns - 1) } else { column };
        let shift = if i == 0 && s.headline.is_some() {
            (across - own) / 2.0
        } else {
            column as f64 * (widest + GUTTER * s.x) + if leftward { widest - own } else { 0.0 }
        };
        let mut letters = Vec::new();
        for (name, mut polygons, after_space) in words {
            let mut bounds: Option<Rect> = None;
            for p in polygons.iter_mut().flatten() {
                *p = project(Point::new(p.x + shift, p.y));
                bounds = Some(bounds.map_or(Rect::from_points(*p, *p), |b| b.union_pt(*p)));
            }
            let Some(b) = bounds else { continue };
            let (x0, y0) = (b.x0.floor().max(0.0), b.y0.floor().max(0.0));
            let (lw, lh) = ((b.x1 - x0).ceil() as usize + 1, (b.y1 - y0).ceil() as usize + 1);
            polygons.iter_mut().flatten().for_each(|p| *p = Point::new(p.x - x0, p.y - y0));
            for (i, c) in cover(&polygons, lw, lh).iter().enumerate() {
                let (x, y) = (x0 as usize + i % lw, y0 as usize + i / lw);
                if x < wu && y < hu {
                    layer[y * wu + x] = layer[y * wu + x].max(*c);
                }
            }
            letters.push((name, b, after_space));
        }
        lines.push(letters);
    }
    let soft = blur(&layer, wu, hu, (0.022 * s.x).max(0.5));
    let mottle = Noise::new(&mut r, wu, hu, 0.4 * s.x);
    let grain = Noise::new(&mut r, wu, hu, 2.0);
    let stain = Noise::new(&mut r, wu, hu, 9.0 * s.x);
    let ink: Vec<u8> = soft
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let (x, y) = ((i % wu) as f64, (i / wu) as f64);
            let v = ((f64::from(v) - 0.2) / 0.5).clamp(0.0, 1.0);
            let dark = 0.82 + 0.14 * mottle.at(x, y);
            let paper = 0.08 + 0.06 * stain.at(x, y) + 0.04 * grain.at(x, y);
            let light = 1.0 - s.shade * (0.5 + 0.5 * (x / w + y / h - 1.0));
            let bright = (1.0 - (paper + v * (dark - paper))) * light + 0.05 * (r.next() - 0.5);
            ((1.0 - bright).clamp(0.0, 1.0) * 255.0).round() as u8
        })
        .collect();
    // Dust.
    let mut picture = ink;
    for _ in 0..60 {
        let (cx, cy, radius) = (r.next() * w, r.next() * h, (0.02 + 0.05 * r.next()) * s.x);
        for y in (cy - radius).max(0.0) as usize..((cy + radius) as usize + 1).min(hu) {
            for x in (cx - radius).max(0.0) as usize..((cx + radius) as usize + 1).min(wu) {
                if (x as f64 - cx).hypot(y as f64 - cy) < radius {
                    picture[y * wu + x] = 215;
                }
            }
        }
    }
    Ok(Page { picture: Picture::new(wu as u32, hu as u32, picture).map_err(|e| e.to_string())?, lines })
}

/// A reading with the letters of the fonts, without the family of `own`.
pub fn reading(kind: Kind, script: Script, own: Option<&str>, fonts: &Path) -> Reading {
    compared(Faces::Bench, kind, script, own, fonts)
}

pub fn compared(faces: Faces, kind: Kind, script: Script, own: Option<&str>, fonts: &Path) -> Reading {
    let faces: &[&str] = match faces {
        Faces::Bench => &FONTS,
        Faces::Release => &RELEASE,
        Faces::None => &[],
    };
    let mut out = Reading::new(kind);
    let family = own.and_then(|f| f.split('/').next());
    let mut n = 0;
    for font in faces.iter().filter(|f| script == Script::Hebrew || f.split('/').next() != family) {
        let Ok(face) = Face::open(&fonts.join(font)) else { continue };
        let Some((measure, _)) = face.letter(script.measure(), 1.0) else { continue };
        let x = measure.iter().map(|p| p.bounding_box().y1).fold(0.0, f64::max);
        let letters = script.letters().filter_map(|name| {
            let mut all = name.chars();
            let one = all.next().filter(|_| all.next().is_none());
            let c = one.or_else(|| LIGATURES.iter().find(|l| l.0 == name).map(|l| l.1))?;
            Some((name, face.letter(c, 1.0)?.0))
        });
        out.compare_with(n, x, letters.collect::<Vec<_>>());
        n += 1;
    }
    out
}

/// What was found, beside the truth.
#[derive(Clone, Copy, Default)]
pub struct Score {
    letters: usize,
    found: usize,
    right: usize,
    /// Wrong letters that are shown as doubtful, and right ones that are.
    warned: usize,
    alarms: usize,
    /// Words that begin inside a line; spaces that were not found, and those inside a word.
    words: usize,
    lost: usize,
    false_spaces: usize,
}

impl Set {
    pub fn text(&self) -> String {
        self.headline.into_iter().chain(self.text.lines().map(str::trim).cycle().take(self.lines)).collect::<Vec<_>>().join("\n")
    }
}

impl Score {
    pub fn short(&self) -> String {
        let share = |n: usize| 100.0 * n as f64 / self.letters.max(1) as f64;
        let wrong = self.found - self.right;
        // Of the places between two letters, those with and without a space as they should be.
        let spaces = 100.0 - share(self.lost + self.false_spaces);
        format!(
            "found {:.1} right {:.1} (doubtful: {} of {wrong} wrong, {} right) spaces {spaces:.1} ({} of {} lost, {} false)",
            share(self.found),
            share(self.right),
            self.warned,
            self.alarms,
            self.lost,
            self.words,
            self.false_spaces
        )
    }
}

pub fn overlap(a: Rect, b: Rect) -> f64 {
    let both = a.intersect(b);
    let both = both.width().max(0.0) * both.height().max(0.0);
    both / (a.area() + b.area() - both).max(1e-9)
}

/// Letters of the first page against boxes in its scan, without the first `skip` lines.
pub fn score(reading: &Reading, truth: &[Vec<Known>], skip: usize) -> Score {
    score_of(reading, 0, truth, skip)
}

pub fn score_of(reading: &Reading, scan: usize, truth: &[Vec<Known>], skip: usize) -> Score {
    let mut out = Score::default();
    let Some(page) = reading.page(scan) else { return out };
    let mut seen: Vec<(Rect, String, f64, bool)> = Vec::new();
    for l in reading.lines(scan) {
        for x in l.letters.iter() {
            let b = x.bounds;
            let corners = [(b.x0, b.y0), (b.x1, b.y0), (b.x0, b.y1), (b.x1, b.y1)].map(|c| page.to_scan(c.into()));
            let r = corners.iter().fold(Rect::from_points(corners[0], corners[0]), |r, p| r.union_pt(*p));
            seen.push((r, x.name.clone(), x.doubt, x.space));
        }
    }
    for (name, place, space) in truth.iter().skip(skip).flatten() {
        out.letters += 1;
        out.words += usize::from(*space);
        let best = seen.iter().map(|s| (overlap(s.0, *place), s)).max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((share, s)) = best
            && share > 0.5
        {
            out.found += 1;
            out.lost += usize::from(*space && !s.3);
            out.false_spaces += usize::from(!*space && s.3);
            let right = s.1 == *name;
            out.right += usize::from(right);
            if !right && std::env::var_os("TRACE_BENCH_TEXT").is_some() {
                eprint!(" {name}>{}", s.1);
            }
            out.warned += usize::from(!right && s.2 >= DOUBTFUL);
            out.alarms += usize::from(right && s.2 >= DOUBTFUL);
        }
    }
    out
}

/// The page with boxes and names. Wrong names are red.
fn picture(reading: &Reading, truth: &[Vec<Known>], fonts: &Path) -> Option<RgbImage> {
    let page = reading.page(0)?;
    let zoom = (22.0 / reading.x_height()).min(2.0);
    let (w, h) = ((f64::from(page.ink.width()) * zoom) as u32, (f64::from(page.ink.height()) * zoom) as u32);
    let mut out = RgbImage::from_pixel(w.max(1), h.max(1), Rgb([255, 255, 255]));
    let ink = image::GrayImage::from_raw(page.ink.width(), page.ink.height(), page.ink.ink().to_vec())?;
    let small = image::imageops::resize(&ink, w.max(1), h.max(1), image::imageops::FilterType::Triangle);
    for (p, i) in out.pixels_mut().zip(small.pixels()) {
        let g = 255 - (u16::from(i.0[0]) * 3 / 5) as u8;
        *p = Rgb([g, g, g]);
    }
    let faces: Vec<Face> = [FONTS[14], FONTS[17], FONTS[0], FONTS[25]].iter().filter_map(|f| Face::open(&fonts.join(f)).ok()).collect();
    let mut put = |x: i64, y: i64, c: [u8; 3], a: f32| {
        if x >= 0 && y >= 0 && x < i64::from(w) && y < i64::from(h) {
            let p = out.get_pixel_mut(x as u32, y as u32);
            for (o, n) in p.0.iter_mut().zip(c) {
                *o = (f32::from(*o) * (1.0 - a) + f32::from(n) * a) as u8;
            }
        }
    };
    for line in reading.lines(0) {
        for l in line.letters.iter() {
            let b = l.bounds;
            let middle = page.to_scan(b.center());
            let true_name = truth.iter().flatten().find(|t| t.1.contains(middle)).map(|t| t.0.as_str());
            let wrong = !truth.is_empty() && true_name != Some(l.name.as_str());
            let color = if l.doubt >= DOUBTFUL { [225, 130, 0] } else { [110, 150, 215] };
            let (x0, y0, x1, y1) = ((b.x0 * zoom) as i64 - 1, (b.y0 * zoom) as i64 - 1, (b.x1 * zoom) as i64 + 1, (b.y1 * zoom) as i64 + 1);
            for x in x0..=x1 {
                put(x, y0, color, 0.9);
                put(x, y1, color, 0.9);
            }
            for y in y0..=y1 {
                put(x0, y, color, 0.9);
                put(x1, y, color, 0.9);
            }
            let ink = if wrong { [220, 20, 20] } else { [0, 90, 60] };
            let mut at = b.center().x * zoom - 4.0 * l.name.chars().count() as f64;
            for c in l.name.chars() {
                let Some((paths, advance)) = faces.iter().find_map(|f| f.letter(c, 9.5 / f.cap())) else { continue };
                let mut polygons = flatten(&paths, 0.1);
                polygons.iter_mut().flatten().for_each(|p| *p = Point::new(p.x + 4.0, 14.0 - p.y));
                for (i, a) in cover(&polygons, 28, 22).iter().enumerate() {
                    let foot = (l.anchor.y + 0.95 * line.x_height) * zoom;
                    put(at as i64 - 4 + (i % 28) as i64, foot as i64 - 14 + (i / 28) as i64, ink, a.min(1.0));
                }
                at += advance;
            }
        }
    }
    Some(out)
}

/// The three ways of naming a page: nothing typed, the first lines typed, all pasted.
fn measure(name: &str, mut reading: Reading, text: &str, truth: Option<&[Vec<Known>]>, out: &Path, fonts: &Path, note: &str) -> Result<(), String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut pasted = reading.clone();
    let begun = Instant::now();
    let taken = pasted.paste(0, text, &|| false).map_err(|e| e.to_string())?;
    let paste = begun.elapsed().as_secs_f64();
    // Without known places the pasted text gives them.
    let own: Vec<Vec<Known>> = match truth {
        Some(t) => t.to_vec(),
        None => {
            let page = pasted.page(0).ok_or("no page")?;
            let to_scan = |b: Rect| Rect::from_points(page.to_scan(b.origin()), page.to_scan(Point::new(b.x1, b.y1)));
            pasted.lines(0).iter().map(|l| l.letters.iter().map(|x| (x.name.clone(), to_scan(x.bounds), x.space)).collect()).collect()
        }
    };
    let file = name.replace([' ', ','], "-");
    let save = |r: &Reading, kind: &str| match picture(r, &own, fonts) {
        Some(p) => p.save(out.join(format!("page-{file}-{kind}.png"))).map_err(|e| e.to_string()),
        None => Ok(()),
    };
    let alone = score(&reading, &own, 0);
    save(&reading, "alone")?;
    let mut slowest = 0.0f64;
    for (k, line) in lines.iter().enumerate().take(6) {
        let begun = Instant::now();
        reading.type_line(0, k, Some(line));
        slowest = slowest.max(begun.elapsed().as_secs_f64());
    }
    let few = score(&reading, &own, 6);
    save(&reading, "six")?;
    let all = score(&pasted, &own, 0);
    save(&pasted, "all")?;
    let missing: usize = pasted.lines(0).iter().map(|l| l.missing.len()).sum();
    println!("page {name}: {} letters, {} lines of {}{note}", own.iter().map(Vec::len).sum::<usize>(), reading.lines(0).len(), lines.len());
    println!("    alone:     {}", alone.short());
    println!("    six typed: {}   slowest line {:.0} ms", few.short(), slowest * 1000.0);
    println!("    all typed: {}   {taken} lines, {missing} characters without ink, {:.1} s", all.short(), paste);
    if std::env::var_os("TRACE_BENCH_TEXT").is_some() {
        for l in reading.lines(0) {
            println!("    | {}", l.text);
        }
    }
    Ok(())
}

pub fn page(i: usize, out: &Path, fonts: &Path) -> Result<(), String> {
    let s = SETS.get(i).ok_or("no such page")?;
    let page = set(s, fonts)?;
    let kind = if s.by_hand { Kind::Handwriting } else { Kind::Print };
    let mut reading = reading(kind, s.script, Some(s.font), fonts);
    let begun = Instant::now();
    reading.add(page.picture, Default::default(), Default::default(), &|| false).map_err(|e| e.to_string())?;
    let note = note(&reading, begun);
    measure(s.name, reading, &s.text(), Some(&page.lines), out, fonts, &note)
}

fn note(reading: &Reading, begun: Instant) -> String {
    let (Some(page), Some(ink)) = (reading.page(0), reading.ink(0)) else { return String::new() };
    format!(
        ", angle {:.2}, tilt {:.3} {:.3}, threshold {:.0} %, x-height {:.1} px, {:.1} s",
        page.angle,
        page.tilt.0,
        page.tilt.1,
        ink.threshold * 100.0,
        ink.x_height(),
        begun.elapsed().as_secs_f64()
    )
}

/// A scan, what it is, and its text.
pub fn scanned(path: &Path) -> Result<(String, Kind, Script, Picture, String), String> {
    let gray = image::open(path).map_err(|e| e.to_string())?.to_luma8();
    let picture = Picture::new(gray.width(), gray.height(), gray.as_raw().iter().map(|v| 255 - v).collect()).map_err(|e| e.to_string())?;
    let name = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let text = std::fs::read_to_string(path.with_extension("txt")).unwrap_or_default();
    let kind = if name.starts_with("hand") { Kind::Handwriting } else { Kind::Print };
    let script = if name.contains("greek") { Script::Greek } else { Script::Latin };
    Ok((name, kind, script, picture, text))
}

/// A scan with its text in a file of the same name; `hand` or `greek` in the name of the file says
/// what it is. Also its name and what the reading says of the page.
pub fn open(path: &Path, fonts: &Path) -> Result<(String, Reading, String, String), String> {
    let (name, kind, script, picture, text) = scanned(path)?;
    let mut reading = reading(kind, script, None, fonts);
    let begun = Instant::now();
    reading.add(picture, Default::default(), Default::default(), &|| false).map_err(|e| format!("{name}: {e}"))?;
    let note = note(&reading, begun);
    // Boxes drawn by a person: the corners in pixels of the scan, and a name or none.
    for line in std::fs::read_to_string(path.with_extension("box")).unwrap_or_default().lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let place = |i: usize| words.get(i).and_then(|w| w.parse::<f64>().ok()).unwrap_or(f64::NAN);
        let change = Change::Add(Point::new(place(2), place(3)), words.get(4).map(ToString::to_string));
        let begun = Instant::now();
        let done = reading.repair(0, Repair { at: Point::new(place(0), place(1)), change });
        println!("box of {name} {line}: {done}, {:.0} ms", begun.elapsed().as_secs_f64() * 1000.0);
    }
    Ok((name, reading, text, note))
}

pub fn scan(path: &Path, out: &Path, fonts: &Path) -> Result<(), String> {
    let (name, reading, text, note) = open(path, fonts)?;
    measure(&name, reading, &text, None, out, fonts, &note)
}

pub fn scans(folder: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = folder
        .and_then(|f| std::fs::read_dir(f).ok())
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "png" || x == "jpg"))
        .collect();
    out.sort();
    out
}
