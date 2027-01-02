//! Whole pages: set from a font as an old print or a photo, with every letter's name and place
//! known, read by `glyphcraft_scan::reading` and compared; and scans from a folder with the text
//! typed by a person beside them.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Instant;

use glyphcraft_geom::{Point, Rect, Shape};
use glyphcraft_scan::reading::{Before, Change, DOUBTFUL, Letter, Line, Reading, Repair, Said};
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
    /// Lines and columns run from right to left.
    pub leftward: bool,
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
    leftward: false,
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
    Set { name: "right to left", font: "noto-sans-hebrew/NotoSansHebrew-Regular.ttf", text: HEBREW, lines: 10, leftward: true, ..PLAIN },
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
        leftward: true,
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
    let measure = face.letter(if s.leftward { 'ה' } else { 'x' }, 1.0).ok_or("no letter to measure")?.0;
    let x_units = measure.iter().map(|p| p.bounding_box().y1).fold(0.0, f64::max);
    let scale = s.x / x_units;
    let mut r = Random(s.name.bytes().map(u64::from).sum::<u64>() * 31 + 5);
    let leading = 2.35 * s.x * if s.leftward { 0.8 } else { 1.0 };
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
    let leftward = s.leftward;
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

/// A box is right when none of its sides is off by more than this, in x-heights.
const OFF: f64 = 0.2;
/// Letters with a wrong name or box that are listed of one run.
const MOST_SHOWN: usize = 40;

impl Set {
    pub fn text(&self) -> String {
        self.headline.into_iter().chain(self.text.lines().map(str::trim).cycle().take(self.lines)).collect::<Vec<_>>().join("\n")
    }
}

/// What was found, beside the truth.
#[derive(Clone, Copy, Default)]
pub struct Score {
    letters: usize,
    /// The right name, and with it the right box.
    named: usize,
    right: usize,
    /// Letters without the right name and box that the person is shown, by [`Letter::is_open`] or ink left over, and right ones that are.
    shown: usize,
    alarms: usize,
    /// The same by the doubt of their place.
    doubted: usize,
    false_doubts: usize,
    /// Words that begin inside a line; spaces that were not found, and those inside a word.
    words: usize,
    lost: usize,
    false_spaces: usize,
}

impl Score {
    pub fn short(&self) -> String {
        let share = |n: usize| 100.0 * n as f64 / self.letters.max(1) as f64;
        let wrong = self.letters - self.right;
        format!(
            "named {:.1} right {:.1} ({} of {wrong} wrong are shown, {} right ones; doubt: {} and {}) spaces {} of {} lost, {} false",
            share(self.named),
            share(self.right),
            self.shown,
            self.alarms,
            self.doubted,
            self.false_doubts,
            self.lost,
            self.words,
            self.false_spaces
        )
    }

    fn and(self, o: Score) -> Score {
        Score {
            letters: self.letters + o.letters,
            named: self.named + o.named,
            right: self.right + o.right,
            shown: self.shown + o.shown,
            alarms: self.alarms + o.alarms,
            doubted: self.doubted + o.doubted,
            false_doubts: self.false_doubts + o.false_doubts,
            words: self.words + o.words,
            lost: self.lost + o.lost,
            false_spaces: self.false_spaces + o.false_spaces,
        }
    }

    fn share(&self) -> f64 {
        100.0 * self.right as f64 / self.letters.max(1) as f64
    }
}

fn overlap(a: Rect, b: Rect) -> f64 {
    let both = a.intersect(b);
    let both = both.width().max(0.0) * both.height().max(0.0);
    both / (a.area() + b.area() - both).max(1e-9)
}

/// A box of the page in its scan.
fn in_scan(reading: &Reading, scan: usize, b: Rect) -> Rect {
    let Some(page) = reading.page(scan) else { return b };
    let corners = [(b.x0, b.y0), (b.x1, b.y0), (b.x0, b.y1), (b.x1, b.y1)].map(|c| page.to_scan(c.into()));
    corners.iter().fold(Rect::from_points(corners[0], corners[0]), |r, p| r.union_pt(*p))
}

pub fn score(reading: &Reading, truth: &[Vec<Known>], lines: Range<usize>) -> Score {
    score_of(reading, 0, truth, lines, None)
}

/// Letters of a page against boxes in its scan, in some of the lines. `told`: the wrong ones are listed under this title.
pub fn score_of(reading: &Reading, scan: usize, truth: &[Vec<Known>], lines: Range<usize>, told: Option<&str>) -> Score {
    let mut out = Score::default();
    let own = reading.lines(scan);
    let x = reading.x_height();
    let seen: Vec<(Rect, &Letter)> = own.iter().flat_map(|l| l.letters.iter()).map(|l| (in_scan(reading, scan, l.bounds), l)).collect();
    let left: Vec<Rect> = own.iter().flat_map(|l| l.left.iter()).map(|b| in_scan(reading, scan, *b)).collect();
    let mut listed = 0;
    for (line, letters) in truth.iter().enumerate().filter(|(i, _)| lines.contains(i)) {
        for (k, (name, place, space)) in letters.iter().enumerate() {
            out.letters += 1;
            out.words += usize::from(*space);
            let best = seen.iter().map(|s| (overlap(s.0, *place), s)).filter(|b| b.0 > 0.0).max_by(|a, b| a.0.total_cmp(&b.0));
            let named = best.is_some_and(|(share, (_, l))| share > 0.5 && l.name == *name);
            let sides = |b: Rect| [b.x0 - place.x0, b.y0 - place.y0, b.x1 - place.x1, b.y1 - place.y1].map(|v| v / x);
            let right = named && best.is_some_and(|(_, (b, _))| sides(*b).iter().all(|v| v.abs() <= OFF));
            let over = left.iter().any(|b| overlap(*b, *place) > 0.3);
            let open = over || best.is_none_or(|(_, (_, l))| l.is_open());
            let doubt = open || best.is_none_or(|(_, (_, l))| l.doubt >= DOUBTFUL);
            out.named += usize::from(named);
            out.right += usize::from(right);
            out.shown += usize::from(!right && open);
            out.alarms += usize::from(right && open);
            out.doubted += usize::from(!right && doubt);
            out.false_doubts += usize::from(right && doubt);
            if let Some((_, (_, l))) = best.filter(|b| b.0 > 0.5) {
                out.lost += usize::from(*space && !l.space);
                out.false_spaces += usize::from(!*space && l.space);
            }
            if let Some(title) = told.filter(|_| !right && listed < MOST_SHOWN) {
                listed += 1;
                let text: String = letters.iter().enumerate().map(|(i, l)| if i == k { format!("[{}]", l.0) } else { l.0.clone() }).collect();
                let found = best.map_or_else(
                    || "nothing".to_string(),
                    |(_, (b, l))| {
                        format!("{}{} off {}", l.name, if l.is_open() { " (shown)" } else { "" }, sides(*b).map(|v| format!("{v:+.2}")).join(" "))
                    },
                );
                println!("    wrong\t{title}\tline {}\t{text}\t{found}", line + 1);
            }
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
            let color = if l.is_open() { [225, 130, 0] } else { [110, 150, 215] };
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

/// By turns a letter too many, one too few and a wrong one, at places spread over the lines.
fn odd(lines: &[&str]) -> String {
    let change = |(k, line): (usize, &&str)| {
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
    lines.iter().enumerate().map(change).collect::<Vec<_>>().join("\n")
}

/// The same letters in the same places.
fn is_same(a: &[Line], b: &[Line]) -> bool {
    let of = |lines: &[Line]| -> Vec<(String, [f64; 4], bool, bool)> {
        lines
            .iter()
            .flat_map(|l| l.letters.iter())
            .map(|l| (l.name.clone(), [l.bounds.x0, l.bounds.y0, l.bounds.x1, l.bounds.y1], l.space, l.stuck))
            .collect()
    };
    of(a) == of(b)
}

/// The page with some of its lines typed.
fn with_lines(fresh: &Reading, lines: &[&str], which: Range<usize>) -> Result<Reading, String> {
    let mut out = fresh.clone();
    let said = which.filter_map(|k| Some(Said { at: fresh.middle(0, k)?, text: lines.get(k)?.to_string(), joined: None }));
    out.restore(0, &Before { said: said.collect(), repairs: Vec::new() }, &|| false).map_err(|e| e.to_string())?;
    Ok(out)
}

/// A page with its text given in several ways.
fn measure(name: &str, fresh: Reading, text: &str, truth: Option<&[Vec<Known>]>, out: &Path, fonts: &Path, note: &str) -> Result<(), String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let paste = |text: &str| -> Result<(Reading, usize, f64), String> {
        let mut next = fresh.clone();
        let begun = Instant::now();
        let taken = next.paste(0, text, &|| false).map_err(|e| e.to_string())?;
        Ok((next, taken, begun.elapsed().as_secs_f64()))
    };
    let (all, taken, took) = paste(text)?;
    // Without known places the pasted text gives them.
    let own: Vec<Vec<Known>> = match truth {
        Some(t) => t.to_vec(),
        None => all.lines(0).iter().map(|l| l.letters.iter().map(|x| (x.name.clone(), in_scan(&all, 0, x.bounds), x.space)).collect()).collect(),
    };
    let whole = 0..own.len();
    let file = name.replace([' ', ','], "-");
    let missing: usize = all.lines(0).iter().map(|l| l.missing.len()).sum();
    let left: usize = all.lines(0).iter().map(|l| l.left.len()).sum();
    println!("page {name}: {} letters, {} lines of {}{note}", own.iter().map(Vec::len).sum::<usize>(), fresh.lines(0).len(), lines.len());
    println!(
        "    all typed:    {}   {taken} lines, {missing} characters without ink, {left} pieces of ink left over, {took:.2} s",
        score_of(&all, 0, &own, whole.clone(), Some(name)).short()
    );
    if let Some(p) = picture(&all, &own, fonts) {
        p.save(out.join(format!("page-{file}.png"))).map_err(|e| e.to_string())?;
    }
    println!("    with mistakes: {}", score(&paste(&odd(&lines))?.0, &own, whole.clone()).short());
    let (running, _, _) = paste(&lines.join(" "))?;
    let typed = running.lines(0);
    let places = lines.iter().zip(&typed).filter(|(line, l)| l.typed.as_deref() == Some(**line)).count();
    println!("    running text: {}   {places} of {} lines broken as on the page", score(&running, &own, whole.clone()).short(), lines.len());
    if fresh.lines(0).len() != lines.len() || own.len() != lines.len() {
        return Ok(());
    }
    // A text with line breaks that lacks some lines of the page.
    let middle = lines.len() / 2;
    let parts: [(&str, Vec<usize>); 4] = [
        ("without two lines", (0..lines.len()).filter(|i| *i != lines.len() / 5 && *i != lines.len() * 3 / 5).collect()),
        ("the first three", (0..lines.len().min(3)).collect()),
        ("five of the middle", (middle..(middle + 5).min(lines.len())).collect()),
        ("the last two", (lines.len().saturating_sub(2)..lines.len()).collect()),
    ];
    for (title, part) in parts {
        let text: Vec<&str> = part.iter().filter_map(|i| lines.get(*i).copied()).collect();
        let typed = paste(&text.join("\n"))?.0.lines(0);
        let right = part.iter().filter(|i| typed.get(**i).and_then(|l| l.typed.as_deref()) == lines.get(**i).copied()).count();
        println!("    {title}: {right} of {} lines where they are on the page", part.len());
    }
    let again = with_lines(&fresh, &lines, whole.clone())?;
    println!("    opened again: {}", if is_same(&all.lines(0), &again.lines(0)) { "the same" } else { "NOT THE SAME" });
    // Short pages: each by itself, or two together.
    for n in [1, 2, 3] {
        let (mut alone, mut both) = (Score::default(), Score::default());
        let pairs = lines.len() / (2 * n);
        for k in (0..pairs).step_by(pairs.div_ceil(6).max(1)).map(|k| 2 * n * k) {
            for part in [k..k + n, k + n..k + 2 * n] {
                alone = alone.and(score(&with_lines(&fresh, &lines, part.clone())?, &own, part));
            }
            both = both.and(score(&with_lines(&fresh, &lines, k..k + 2 * n)?, &own, k..k + 2 * n));
        }
        println!("    {n} lines by themselves: {:.1}, two such pages together: {:.1}   ({} letters)", alone.share(), both.share(), both.letters);
    }
    Ok(())
}

pub fn page(i: usize, out: &Path, fonts: &Path) -> Result<(), String> {
    let s = SETS.get(i).ok_or("no such page")?;
    let page = set(s, fonts)?;
    let mut reading = Reading::new(if s.by_hand { Kind::Handwriting } else { Kind::Print });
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

/// A scan with its text in a file of the same name; one whose name begins with `hand` is handwriting. Also its name and what the
/// reading says of the page.
pub fn open(path: &Path) -> Result<(String, Reading, String, String), String> {
    let gray = image::open(path).map_err(|e| e.to_string())?.to_luma8();
    let picture = Picture::new(gray.width(), gray.height(), gray.as_raw().iter().map(|v| 255 - v).collect()).map_err(|e| e.to_string())?;
    let name = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let text = std::fs::read_to_string(path.with_extension("txt")).unwrap_or_default();
    let mut reading = Reading::new(if name.starts_with("hand") { Kind::Handwriting } else { Kind::Print });
    let begun = Instant::now();
    reading.add(picture, Default::default(), Default::default(), &|| false).map_err(|e| format!("{name}: {e}"))?;
    let note = note(&reading, begun);
    // Boxes drawn by a person: the corners in pixels of the scan, and a name or none.
    for line in std::fs::read_to_string(path.with_extension("box")).unwrap_or_default().lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let place = |i: usize| words.get(i).and_then(|w| w.parse::<f64>().ok()).unwrap_or(f64::NAN);
        let change = Change::Add(Point::new(place(2), place(3)), words.get(4).map(ToString::to_string));
        let begun = Instant::now();
        let done = reading.repair(0, Repair { at: Point::new(place(0), place(1)), change }, &|| false);
        println!("box of {name} {line}: {done:?}, {:.0} ms", begun.elapsed().as_secs_f64() * 1000.0);
    }
    Ok((name, reading, text, note))
}

/// The letters of a scan as a person checked them: line, left, top, right, bottom, 1 after a space, name.
fn checked(path: &Path) -> Option<Vec<Vec<Known>>> {
    let text = std::fs::read_to_string(path.with_extension("letters")).ok()?;
    let mut out: Vec<Vec<Known>> = Vec::new();
    for part in text.lines().map(|l| l.split('\t').collect::<Vec<_>>()) {
        let number = |i: usize| part.get(i).and_then(|v| v.parse::<f64>().ok());
        let line = number(0)? as usize;
        out.resize(out.len().max(line + 1), Vec::new());
        out.get_mut(line)?.push((part.get(6)?.to_string(), Rect::new(number(1)?, number(2)?, number(3)?, number(4)?), number(5)? > 0.0));
    }
    Some(out)
}

pub fn scan(path: &Path, out: &Path, fonts: &Path) -> Result<(), String> {
    let (name, reading, text, note) = open(path)?;
    measure(&name, reading, &text, checked(path).as_deref(), out, fonts, &note)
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
