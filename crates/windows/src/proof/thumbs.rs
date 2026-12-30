//! The small pages that stand for the kinds of sheet, drawn with the letters of the open font.

use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::Cx;
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_model::Font;
use kurbo::{PathEl, Point};

use super::{ALL, BESIDE, LINE, SELECTED, SIZES, TEXT};

const INK: Color32 = Color32::from_rgb(0x1d, 0x1f, 0x22);
const FRAME: Color32 = Color32::from_rgb(0xc5, 0xca, 0xd0);
const RULE: Color32 = Color32::from_rgb(0xd9, 0xdc, 0xe0);
const WORDS: &str = "Typography is the work of arranging letters so that written words can be read with ease";

/// The glyphs the small pages are drawn with.
#[derive(Default)]
struct Letters {
    master: String,
    /// Another master, for the sheet of fonts side by side.
    other: String,
    grid: Vec<String>,
    word: Vec<String>,
    text: Vec<String>,
    one: Vec<String>,
    hinted: Vec<String>,
    pairs: Vec<Vec<String>>,
}

#[derive(Default)]
pub struct Thumbs {
    of: Option<(u64, u64)>,
    letters: Letters,
}

impl Thumbs {
    /// Looks up the glyphs once for each state of the font.
    pub fn read(&mut self, cx: &Cx<'_>) {
        let (Some(doc), Some(font)) = (cx.doc(), cx.font()) else { return };
        if self.of == Some((doc.id, doc.revision)) {
            return;
        }
        self.of = Some((doc.id, doc.revision));
        self.letters = read(font);
    }

    pub fn paint(&self, ui: &Ui, cx: &Cx<'_>, sheet: usize, page: Rect) {
        let painter = ui.painter().with_clip_rect(page.intersect(ui.clip_rect()));
        ui.painter().rect(page, 0.0, Color32::WHITE, Stroke::new(1.0, FRAME), StrokeKind::Outside);
        let Some(doc) = cx.doc() else { return };
        let letters = &self.letters;
        let pen = Pen { painter: &painter, cx, doc };
        let at = |x: f32, y: f32| page.min + vec2(x, y);
        let rule = |y: f32| painter.hline((page.left() + 4.0)..=(page.right() - 4.0), page.top() + y, Stroke::new(0.5, RULE));
        match sheet {
            ALL => {
                for (place, name) in letters.grid.iter().enumerate() {
                    let (x, y) = ((place % 6) as f32, (place / 6) as f32);
                    pen.line(&letters.master, std::slice::from_ref(name), at(5.0 + x * 7.8, 10.0 + y * 8.0), 7.0);
                }
            }
            SELECTED => {
                for y in [12.0, 27.0, 52.0, 62.0] {
                    rule(y);
                }
                for x in [13.0, 41.0] {
                    painter.vline(page.left() + x, (page.top() + 5.0)..=(page.bottom() - 5.0), Stroke::new(0.5, RULE));
                }
                if let Some(name) = letters.one.first() {
                    pen.drawing(&letters.master, name, page);
                }
            }
            SIZES => {
                let mut y = 3.0;
                for high in [13.0, 11.0, 9.5, 8.0, 7.0, 6.0, 5.0, 4.0] {
                    y += high * 0.95;
                    pen.line(&letters.master, &letters.word, at(4.0, y), high);
                }
            }
            TEXT => {
                let mut rest = letters.text.as_slice();
                for (x, mut y, wide, high, lines) in [(4.0, 8.0, 46.0, 5.5, 4), (4.0, 34.0, 21.0, 3.8, 8), (29.0, 34.0, 21.0, 3.8, 8)] {
                    for _ in 0..lines {
                        rest = pen.fill(&letters.master, rest, &letters.text, at(x, y), high, wide);
                        y += high * 1.1;
                    }
                }
            }
            BESIDE => {
                let mut y = 3.0;
                for high in [9.0, 8.0, 7.0, 6.0, 5.0, 4.0] {
                    y += high * 1.2;
                    let short = letters.word.get(..3).unwrap_or(&letters.word);
                    pen.line(&letters.master, short, at(4.0, y), high);
                    pen.line(&letters.other, short, at(29.0, y), high);
                    rule(y + 3.0);
                }
            }
            LINE => {
                let line = cx.tab().zip(cx.line_now()).and_then(|(tab, at)| tab.lines().get(at)).map(|line| line.letters.as_slice());
                let line: &[String] =
                    line.filter(|line| !line.is_empty()).map_or(&letters.word, |line| line.get(..line.len().min(12)).unwrap_or(line));
                // As large as fits.
                let high = (12.0 * (page.width() - 8.0) / pen.width(&letters.master, line, 12.0).max(1.0)).min(12.0);
                let wide = pen.width(&letters.master, line, high);
                pen.line(&letters.master, line, at((page.width() - wide) / 2.0, 39.0), high);
            }
            4 => {
                for (place, pair) in letters.pairs.iter().enumerate() {
                    let y = 13.0 + place as f32 * 12.0;
                    pen.line(&letters.master, pair, at(5.0, y), 7.0);
                    pen.line(&letters.master, pair, at(32.0, y), 7.0);
                    painter.hline((page.left() + 24.0)..=(page.left() + 28.0), page.top() + y - 2.5, Stroke::new(0.5, FRAME));
                    rule(y + 4.0);
                }
            }
            _ => {
                let blue = Color32::from_rgb(0xc3, 0xd4, 0xf4);
                let orange = Color32::from_rgb(0xe0, 0x9a, 0x3c);
                for x in [15.0, 33.0] {
                    painter.rect_filled(Rect::from_min_size(at(x, 5.0), vec2(5.0, 60.0)), 0.0, blue);
                }
                for y in [27.0, 53.0] {
                    painter.hline((page.left() + 3.0)..=(page.right() - 3.0), page.top() + y, Stroke::new(1.0, orange));
                }
                let wide = pen.width(&letters.master, &letters.hinted, 52.0);
                pen.line(&letters.master, &letters.hinted, at((page.width() - wide) / 2.0, 53.0), 52.0);
            }
        }
    }
}

fn read(font: &Font) -> Letters {
    let master = font.masters.first().map(|master| master.id.clone()).unwrap_or_default();
    let other = font.masters.last().map(|master| master.id.clone()).unwrap_or_default();
    let mut codes = std::collections::HashMap::new();
    let mut drawn = Vec::new();
    for glyph in font.glyphs.iter() {
        if !glyph.export || glyph.layer(&master).is_none_or(|layer| layer.shapes.is_empty()) {
            continue;
        }
        for code in &glyph.unicodes {
            codes.entry(*code).or_insert_with(|| glyph.name.to_string());
        }
        if drawn.len() < 48 {
            drawn.push((glyph.unicodes.first().copied(), glyph.name.to_string()));
        }
    }
    let space = font.encoded_glyph(u32::from(' ')).map(|glyph| glyph.name.to_string());
    // A font that lacks the letters of a sample shows those it has.
    let spell = |words: &str| -> Vec<String> {
        let own = |letter: char| if letter == ' ' { space.clone() } else { codes.get(&u32::from(letter)).cloned() };
        let found: Vec<String> = words.chars().filter_map(own).collect();
        let missing = words.chars().filter(|letter| *letter != ' ' && !codes.contains_key(&u32::from(*letter))).count();
        match missing * 2 > words.chars().count() {
            true => drawn.iter().map(|one| one.1.clone()).cycle().take(words.chars().count()).collect(),
            false => found,
        }
    };
    let grid = drawn.iter().filter(|one| one.0.is_some_and(|code| code > 32)).chain(&drawn).take(48).map(|one| one.1.clone()).collect();
    Letters {
        grid,
        word: spell("Hamburg"),
        text: spell(WORDS),
        one: spell("a"),
        hinted: spell("n"),
        pairs: ["fi", "12", "H-", "ff", "ao"].iter().map(|pair| spell(pair)).collect(),
        master,
        other,
    }
}

struct Pen<'a> {
    painter: &'a Painter,
    cx: &'a Cx<'a>,
    doc: &'a DocState,
}

impl Pen<'_> {
    fn advance(&self, master: &str, name: &str, scale: f32) -> f32 {
        let width = self.doc.font.glyph(name).and_then(|glyph| glyph.layer(master)).map_or(0.0, |layer| layer.width);
        (width as f32 * scale).clamp(0.0, 1000.0)
    }

    fn scale(&self, high: f32) -> f32 {
        high / f32::from(self.doc.font.units_per_em.max(1))
    }

    fn width(&self, master: &str, names: &[String], high: f32) -> f32 {
        names.iter().map(|name| self.advance(master, name, self.scale(high))).sum()
    }

    /// Glyphs in a row from `at` on the baseline, `high` points to the em, as far as they are seen.
    fn line(&self, master: &str, names: &[String], mut at: Pos2, high: f32) {
        let scale = self.scale(high);
        for name in names {
            if at.x > self.painter.clip_rect().right() {
                break;
            }
            self.cx.letters.paint(self.painter, self.doc, name, master, at, scale, INK);
            at.x += self.advance(master, name, scale);
        }
    }

    /// A line `wide` points long of the glyphs that are next; gives those left, or `all` again when none are.
    fn fill<'a>(&self, master: &str, rest: &'a [String], all: &'a [String], at: Pos2, high: f32, wide: f32) -> &'a [String] {
        let rest = if rest.is_empty() { all } else { rest };
        let mut long = 0.0;
        let fits = rest
            .iter()
            .take_while(|name| {
                long += self.advance(master, name, self.scale(high));
                long <= wide
            })
            .count();
        let (line, after) = rest.split_at(fits.max(1).min(rest.len()));
        self.line(master, line, at, high);
        after
    }

    /// One glyph as a page of it shows it: filled pale, with its outline and points.
    fn drawing(&self, master: &str, name: &str, page: Rect) {
        let Some(path) = self.cx.letters.outline(self.doc, name, master) else { return };
        let scale = self.scale(58.0);
        let wide = self.advance(master, name, scale);
        let origin = pos2(page.center().x - wide / 2.0, page.top() + 52.0);
        fill(self.painter, &path, origin, scale, Color32::from_rgb(0xe6, 0xe8, 0xeb));
        let place = |point: Point| origin + vec2(point.x as f32 * scale, -(point.y as f32) * scale);
        let mut ends = Vec::new();
        outline(self.painter, &path, scale, place, &mut ends);
        for end in ends.into_iter().take(80) {
            self.painter.rect_filled(Rect::from_center_size(end, vec2(1.6, 1.6)), 0.0, INK);
        }
    }
}

/// Draws the lines of `path`, and gives where its segments end.
fn outline(painter: &Painter, path: &BezPath, scale: f32, place: impl Fn(Point) -> Pos2, ends: &mut Vec<Pos2>) {
    let stroke = Stroke::new(0.7, INK);
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    let tolerance = f64::from(0.25 / scale.max(1e-6));
    kurbo::flatten(path.iter(), tolerance, |element| match element {
        PathEl::MoveTo(point) => (start, last) = (point, point),
        PathEl::LineTo(point) => {
            painter.line_segment([place(last), place(point)], stroke);
            last = point;
        }
        PathEl::ClosePath => {
            painter.line_segment([place(last), place(start)], stroke);
        }
        _ => {}
    });
    ends.extend(path.elements().iter().filter_map(|element| element.end_point()).map(&place));
}
