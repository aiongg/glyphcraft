//! `cargo run -p glyphcraft-han-data -- han-parts <folder>`: the components of Han characters, from Taiwan's CNS11643 open data, into
//! `crates/glyphdata/data/han-parts.bin`. The folder holds, unpacked from `Properties.zip`, `CNS_component.txt` and
//! `CNS_component_ref.txt`, the pictures of `CNS_component_word.zip` in `parts/`, and `Unicode/` of `MapingTables.zip`;
//! and `Jigmo.CJK-Strokes.woff2` of the font Jigmo (CC0), for the pictures of the strokes.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::path::Path;

use glyphcraft_glyphdata::han_parts::{self, Character, Component, Kind, Picture};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

const OUT: &str = "crates/glyphdata/data/han-parts.bin";

const LEFT: u8 = 0;
const TOP: u8 = 2;
const BOTTOM: u8 = 3;

/// The components that are no character of their own but plainly the form one takes at a place: the number in the list,
/// the character and the place. Named by eye from the pictures; one that is not sure is left to its number.
const FORMS: &[(u16, u32, u8)] = &[
    (49, 0x516B, BOTTOM),
    (50, 0x513F, BOTTOM),
    (100, 0x571F, LEFT),
    (103, 0x5DE5, LEFT),
    (106, 0x5927, TOP),
    (156, 0x5973, LEFT),
    (161, 0x5C0F, TOP),
    (185, 0x6728, LEFT),
    (186, 0x6728, BOTTOM),
    (208, 0x6B62, LEFT),
    (239, 0x5915, LEFT),
    (250, 0x706B, LEFT),
    (300, 0x4E14, LEFT),
    (323, 0x751F, LEFT),
    (326, 0x79BE, LEFT),
    (327, 0x79BE, TOP),
    (333, 0x74DC, LEFT),
    (340, 0x7ACB, LEFT),
    (357, 0x8033, LEFT),
    (382, 0x8089, LEFT),
    (386, 0x8012, LEFT),
    (397, 0x821F, LEFT),
    (413, 0x826E, LEFT),
    (430, 0x91CC, LEFT),
    (454, 0x96E8, TOP),
];

fn read(folder: &str, name: &str) -> Result<String, String> {
    let path = Path::new(folder).join(name);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

/// A code point that is a character programs share: not private, and not a compatibility copy of another.
fn is_character(code: u32) -> bool {
    !matches!(code, 0xE000..=0xF8FF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F | 0xF0000..)
}

pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let [folder] = args else { return Err("usage: cargo run -p glyphcraft-han-data -- han-parts <folder with the CNS11643 files>".into()) };

    let mut codes: HashMap<String, u32> = HashMap::new();
    let tables = Path::new(folder).join("Unicode");
    for entry in std::fs::read_dir(&tables).map_err(|e| format!("{}: {e}", tables.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let mut fields = line.split_whitespace();
            let (Some(cns), Some(code)) = (fields.next(), fields.next()) else { continue };
            if let Ok(code) = u32::from_str_radix(code, 16) {
                codes.insert(cns.to_string(), code);
            }
        }
    }

    // In the order of the list; a character with several ways to divide it is taken the first way.
    let mut characters: Vec<(String, u32, Vec<u16>)> = Vec::new();
    for line in read(folder, "CNS_component.txt")?.lines() {
        let mut fields = line.split('\t');
        let (Some(cns), Some(ways)) = (fields.next(), fields.next()) else { continue };
        let parts: Vec<u16> = ways.split(';').next().unwrap_or("").split(',').filter_map(|n| n.trim().parse().ok()).collect();
        if let Some(&code) = codes.get(cns)
            && !parts.is_empty()
        {
            characters.push((cns.to_string(), code, parts));
        }
    }

    // A character of one component is what that component is.
    let mut own: HashMap<u16, u32> = HashMap::new();
    for (_, code, parts) in &characters {
        if let [part] = parts.as_slice()
            && is_character(*code)
        {
            own.entry(*part).or_insert(*code);
        }
    }
    let mut listed: BTreeMap<u16, u32> = BTreeMap::new();
    for line in read(folder, "CNS_component_ref.txt")?.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let [number, _, code, ..] = fields.as_slice() else { continue };
        if let (Ok(number), Ok(code)) = (number.parse(), u32::from_str_radix(code, 16)) {
            listed.insert(number, code);
        }
    }

    let common: Vec<BTreeSet<u16>> =
        characters.iter().filter(|(cns, ..)| cns.starts_with("1-")).map(|(.., parts)| parts.iter().copied().collect()).collect();
    let order = most_useful_first(common);
    let used = order.len();
    let all: Vec<u16> = order.iter().copied().chain(listed.keys().copied().filter(|n| !order.contains(n))).collect();

    let mut components = Vec::with_capacity(all.len());
    for &number in &all {
        let form = FORMS.iter().find(|(n, ..)| *n == number);
        let kind = match (own.get(&number), listed.get(&number)) {
            (Some(&code), _) => Kind::Character(code),
            (None, Some(&code)) if is_character(code) => Kind::Character(code),
            _ => form.map_or(Kind::Part, |&(_, code, place)| Kind::Form(code, place)),
        };
        let path = Path::new(folder).join("parts").join(format!("{number}.png"));
        let image = image::open(&path).map_err(|e| format!("{}: {e}", path.display()))?.to_rgba8();
        components.push(Component { number, kind, picture: trace(&image) });
    }
    // Two components that are the same character: the second keeps to its number.
    let mut names = BTreeSet::new();
    for part in &mut components {
        if !names.insert(part.name()) {
            part.kind = Kind::Part;
        }
    }

    let places: HashMap<u16, u16> = all.iter().enumerate().filter_map(|(at, &n)| Some((n, u16::try_from(at).ok()?))).collect();
    let characters: Vec<Character> = characters
        .iter()
        .map(|(cns, code, parts)| Character {
            code: *code,
            common: cns.starts_with("1-"),
            parts: parts.iter().filter_map(|n| places.get(n).copied()).collect(),
        })
        .collect();
    let data = han_parts::write(&components, used, &characters, &strokes(folder)?);
    let list = han_parts::read(&data).ok_or("what was written doesn't read back")?;
    println!("{used} components of {} common characters; {} characters, {} KB", list.common(), characters.len(), data.len() / 1024);
    for n in [50, 100, 200, 300, 400, used] {
        println!("  {n} are enough for {}", list.enough_for(|at| at < n));
    }
    std::fs::write(root.join(OUT), data).map_err(|e| format!("{OUT}: {e}"))
}

/// The pen that takes an outline of a font into the square of a picture, its curves as short lines.
struct Flat {
    /// How many units of the font one of the picture is.
    unit: f32,
    top: f32,
    outlines: Picture,
    outline: Vec<[u8; 2]>,
    at: (f32, f32),
}

impl Flat {
    const PIECES: u8 = 6;

    fn put(&mut self, x: f32, y: f32) {
        self.at = (x, y);
        let byte = |v: f32| (v / self.unit).round().clamp(0.0, 255.0) as u8;
        let point = [byte(x), byte(self.top - y)];
        if self.outline.last() != Some(&point) {
            self.outline.push(point);
        }
    }

    fn end(&mut self) {
        let outline = std::mem::take(&mut self.outline);
        if outline.len() >= 3 {
            self.outlines.push(outline);
        }
    }

    fn curve(&mut self, at: impl Fn(f32, (f32, f32)) -> (f32, f32)) {
        let from = self.at;
        for i in 1..=Self::PIECES {
            let (x, y) = at(f32::from(i) / f32::from(Self::PIECES), from);
            self.put(x, y);
        }
    }
}

impl OutlinePen for Flat {
    fn move_to(&mut self, x: f32, y: f32) {
        self.end();
        self.put(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.put(x, y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.curve(|t, from| {
            let s = 1.0 - t;
            (s * s * from.0 + 2.0 * s * t * cx + t * t * x, s * s * from.1 + 2.0 * s * t * cy + t * t * y)
        });
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.curve(|t, from| {
            let s = 1.0 - t;
            let (a, b, c, d) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
            (a * from.0 + b * ax + c * bx + d * x, a * from.1 + b * ay + c * by + d * y)
        });
    }

    fn close(&mut self) {
        self.end();
    }
}

/// The pictures of the 38 strokes, each in the square of the em, whose baseline is 0.88 from its top.
fn strokes(folder: &str) -> Result<Vec<Picture>, String> {
    let name = "Jigmo.CJK-Strokes.woff2";
    let packed = std::fs::read(Path::new(folder).join(name)).map_err(|e| format!("{name}: {e}"))?;
    let unwrapped = glyphcraft_container::woff2::decode(&packed).map_err(|e| format!("{name}: {e}"))?;
    let font = FontRef::new(&unwrapped.sfnt).map_err(|e| format!("{name}: {e}"))?;
    let em = f32::from(font.metrics(Size::unscaled(), LocationRef::default()).units_per_em);
    let outlines = font.outline_glyphs();
    (han_parts::FIRST_STROKE..)
        .take(han_parts::STROKES)
        .map(|code| {
            let missing = || format!("{name} has no U+{code:04X}");
            let glyph = font.charmap().map(code).and_then(|id| outlines.get(id)).ok_or_else(missing)?;
            let mut pen = Flat { unit: em / han_parts::PICTURE, top: 0.88 * em, outlines: Vec::new(), outline: Vec::new(), at: (0.0, 0.0) };
            glyph.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).map_err(|e| format!("U+{code:04X}: {e}"))?;
            pen.end();
            if pen.outlines.is_empty() { Err(missing()) } else { Ok(pen.outlines) }
        })
        .collect()
}

/// The order in which to draw: next is the component that brings the most characters closest to complete, a character
/// that lacks n components counting 1/n² for each.
fn most_useful_first(mut missing: Vec<BTreeSet<u16>>) -> Vec<u16> {
    let mut users: BTreeMap<u16, Vec<usize>> = BTreeMap::new();
    for (at, parts) in missing.iter().enumerate() {
        for &part in parts {
            users.entry(part).or_default().push(at);
        }
    }
    // Scores as whole numbers, so that they compare and add up the same everywhere.
    let score = |users: &[usize], missing: &[BTreeSet<u16>]| -> u64 {
        users.iter().filter_map(|&at| missing.get(at)).filter(|m| !m.is_empty()).map(|m| 1_000_000_000 / (m.len() * m.len()) as u64).sum()
    };
    let mut heap: BinaryHeap<(u64, Reverse<u16>)> = users.iter().map(|(&part, own)| (score(own, &missing), Reverse(part))).collect();
    let mut order = Vec::with_capacity(users.len());
    while let Some((_, Reverse(part))) = heap.pop() {
        let Some(own) = users.get(&part) else { continue };
        // Scores only rise while components are taken, so every one is counted anew before the best is picked.
        let now = score(own, &missing);
        if heap.peek().is_some_and(|(next, _)| now < *next) {
            heap.push((now, Reverse(part)));
            continue;
        }
        order.push(part);
        for &at in own {
            if let Some(m) = missing.get_mut(at) {
                m.remove(&part);
            }
        }
    }
    order
}

/// How far, in pixels, a point of the traced outline may lie from the line that replaces it.
const NEAR: f32 = 0.8;

/// The outlines of the ink of a picture, where it is half opaque: closed, with the ink on the right as seen on screen,
/// so that filled by the nonzero rule holes stay open.
fn trace(image: &image::RgbaImage) -> Vec<Vec<[u8; 2]>> {
    let (width, height) = (i32::try_from(image.width()).unwrap_or(0), i32::try_from(image.height()).unwrap_or(0));
    let ink = |x: i32, y: i32| -> f32 {
        if x < 0 || y < 0 || x >= width || y >= height {
            return 0.0;
        }
        let [r, g, b, a] = image.get_pixel(x as u32, y as u32).0;
        let dark = 1.0 - (f32::from(r) + f32::from(g) + f32::from(b)) / 765.0;
        dark * f32::from(a) / 255.0
    };
    // Each crossing lies on an edge between two neighbouring pixels, known by its place in a doubled grid.
    let mut next: HashMap<(i32, i32), (i32, i32)> = HashMap::new();
    let mut at: HashMap<(i32, i32), (f32, f32)> = HashMap::new();
    for y in -1..height {
        for x in -1..width {
            // The corners clockwise on screen, and the edge that follows each.
            let corners = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
            let values = corners.map(|(x, y)| ink(x, y));
            let inside = values.map(|v| v >= 0.5);
            let mut crossings = Vec::with_capacity(4);
            for side in 0..4 {
                let (a, b) = (side, (side + 1) % 4);
                if inside[a] != inside[b] {
                    let key = (corners[a].0 + corners[b].0, corners[a].1 + corners[b].1);
                    let along = (0.5 - values[a]) / (values[b] - values[a]);
                    let point = |p: i32, q: i32| p as f32 + (q - p) as f32 * along;
                    at.insert(key, (point(corners[a].0, corners[b].0), point(corners[a].1, corners[b].1)));
                    // Going round the cell, the ink ends here where the first corner has it.
                    crossings.push((key, inside[a]));
                }
            }
            // From where the ink ends along the edge of the cell to where it begins again, before or after it.
            let count = crossings.len();
            for (i, &(key, ends)) in crossings.iter().enumerate() {
                if ends {
                    let (to, _) = crossings[(i + count - 1) % count];
                    next.insert(to, key);
                }
            }
        }
    }
    let mut outlines = Vec::new();
    let mut starts: Vec<(i32, i32)> = next.keys().copied().collect();
    starts.sort_unstable();
    for start in starts {
        let mut outline = Vec::new();
        let mut key = start;
        while let Some(following) = next.remove(&key) {
            outline.extend(at.get(&key).copied());
            key = following;
        }
        let outline = simplify(&outline);
        if outline.len() >= 3 {
            let byte = |v: f32| (v * han_parts::PICTURE / (width.max(height).max(2) - 1) as f32).round().clamp(0.0, 255.0) as u8;
            outlines.push(outline.iter().map(|&(x, y)| [byte(x), byte(y)]).collect());
        }
    }
    outlines
}

/// The closed outline with the points left out that lie near the line between their neighbours that stay.
fn simplify(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let count = points.len();
    if count < 4 {
        return points.to_vec();
    }
    let away = |p: (f32, f32), a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        if length == 0.0 { (p.0 - a.0).hypot(p.1 - a.1) } else { (dx * (a.1 - p.1) - dy * (a.0 - p.0)).abs() / length }
    };
    let get = |i: usize| points[i % count];
    let far = (1..count).max_by(|&a, &b| {
        let d = |i: usize| (points[i].0 - points[0].0).hypot(points[i].1 - points[0].1);
        d(a).total_cmp(&d(b))
    });
    let far = far.unwrap_or(count / 2);
    let mut keep = vec![false; count];
    keep[0] = true;
    keep[far] = true;
    let mut spans = vec![(0, far), (far, count)];
    while let Some((from, to)) = spans.pop() {
        let worst = (from + 1..to).map(|i| (i, away(get(i), get(from), get(to)))).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, distance)) = worst
            && distance > NEAR
        {
            keep[i] = true;
            spans.push((from, i));
            spans.push((i, to));
        }
    }
    points.iter().zip(keep).filter_map(|(&p, keep)| keep.then_some(p)).collect()
}
