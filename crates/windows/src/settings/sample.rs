//! The letters on the canvases of the page Colors: a letter with its nodes, outlines behind it, and three letters with
//! kerning between them. They are those of the open font; without one, or when it lacks one of them, those of the app's
//! own typeface.

use std::sync::Arc;

use egui::{Align2, Color32, FontId, Rect, Shape, Stroke, StrokeKind, Ui, pos2};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::{Cx, size};
use glyphcraft_model::{Font, Master, NodeKind, Shape as Drawn};
use kurbo::{Affine, PathEl, Point};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

/// The colors of one canvas.
pub struct Ink {
    pub canvas: Color32,
    pub corner: Color32,
    pub smooth: Color32,
    pub outline: Color32,
    pub background: Color32,
    pub others: Color32,
    pub line: Color32,
    pub zone: Color32,
    pub closer: Color32,
    pub apart: Color32,
    pub group: Color32,
    pub exception: Color32,
    pub fill: Color32,
    pub grid: Color32,
    pub guide: Color32,
    pub font_guide: Color32,
}

#[derive(Clone, Default)]
struct Letter {
    path: Arc<BezPath>,
    /// Its points on the outline, and whether each is smooth.
    nodes: Vec<(Point, bool)>,
    advance: f64,
}

#[derive(Clone, Default)]
struct Letters {
    /// The letter with nodes, the same in another master, the one behind it, and the three with kerning.
    n: Letter,
    other: Letter,
    behind: Letter,
    kerned: [Letter; 3],
    units: f64,
    ascender: f64,
    x_height: f64,
    descender: f64,
}

/// The letters of the typeface, read once.
#[derive(Default)]
pub struct Sample {
    own: Option<Option<Letters>>,
}

/// The height of the drawing in ems: what stands above and below the baseline.
const HIGH: f64 = 1.46;
/// Where the baseline is, from the top.
const BASE: f32 = 0.636;

pub fn paint(ui: &Ui, cx: &Cx<'_>, sample: &mut Sample, rect: Rect, ink: &Ink) {
    let of_font = of_font(cx);
    let letters = match &of_font {
        Some(letters) => letters,
        None => match sample.own.get_or_insert_with(|| of_typeface(ui)) {
            Some(letters) => letters,
            None => return,
        },
    };
    let units = letters.units.max(1.0);
    let [t, o, y] = &letters.kerned;
    let closer = -0.08 * units;
    let apart = 0.03 * units;
    let across = letters.n.advance + t.advance + o.advance + y.advance + closer + apart + 0.12 * units;
    let room = f64::from(rect.width() - 30.0).max(1.0);
    let scale = (f64::from(rect.height()) / (HIGH * units)).min(room / across.max(1.0)) as f32;
    let base = rect.top() + rect.height() * BASE;
    let painter = ui.painter().with_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
    let high = |value: f64| base - value as f32 * scale;

    let over = 0.012 * units;
    for (from, to) in [(0.0, -over), (letters.x_height, letters.x_height + over)] {
        let band = Rect::from_x_y_ranges(rect.x_range(), high(from.max(to))..=high(from.min(to)));
        painter.rect_filled(band, 0.0, ink.zone);
    }
    for level in [letters.ascender, letters.x_height, 0.0, letters.descender] {
        painter.hline(rect.x_range(), high(level), Stroke::new(1.2, ink.line));
    }

    let left = rect.left() + 18.0;
    stroke(&painter, &letters.other.path, pos2(left - 6.0, base), scale, Stroke::new(1.0, ink.others));
    stroke(&painter, &letters.behind.path, pos2(left + 14.0, base - 5.0), scale, Stroke::new(1.2, ink.background));
    // The grid behind the letter, a guide of the font across the canvas and one of the letter through its middle.
    let advance = letters.n.advance as f32 * scale;
    let body = Rect::from_x_y_ranges(left..=left + advance, high(letters.ascender)..=high(letters.descender));
    painter.rect_stroke(body, 0.0, Stroke::new(1.0, ink.grid), StrokeKind::Middle);
    painter.vline(body.center().x, body.y_range(), Stroke::new(1.0, ink.grid));
    painter.hline(rect.x_range(), high(letters.x_height * 0.62), Stroke::new(1.0, ink.font_guide));
    painter.line_segment([pos2(left + advance * 0.2, body.bottom()), pos2(left + advance * 0.55, body.top())], Stroke::new(1.0, ink.guide));
    fill(&painter, &letters.n.path, pos2(left, base), scale, ink.fill);
    stroke(&painter, &letters.n.path, pos2(left, base), scale, Stroke::new(1.2, ink.outline));
    for (point, smooth) in &letters.n.nodes {
        let at = pos2(left + point.x as f32 * scale, base - point.y as f32 * scale);
        match smooth {
            true => {
                painter.circle_filled(at, 2.6, ink.smooth);
            }
            false => {
                painter.rect_filled(Rect::from_center_size(at, egui::vec2(4.6, 4.6)), 0.0, ink.corner);
            }
        }
    }

    let mut x = left + (letters.n.advance + 0.1 * units) as f32 * scale;
    let marks = [Some((closer, ink.closer, ink.group, "@T")), Some((apart, ink.apart, ink.exception, "o")), None];
    for (letter, mark) in letters.kerned.iter().zip(marks) {
        fill(&painter, &letter.path, pos2(x, base), scale, ink.outline);
        let end = x + letter.advance as f32 * scale;
        let Some((kern, band, words, name)) = mark else {
            x = end;
            continue;
        };
        let moved = end + kern as f32 * scale;
        let top = high(letters.x_height) - 0.14 * units as f32 * scale;
        let bottom = high(0.0) + 0.04 * units as f32 * scale;
        painter.rect_filled(Rect::from_x_y_ranges(end.min(moved)..=end.max(moved), top..=bottom), 0.0, band.gamma_multiply(0.85));
        let said = format!("{name} {}", kern.round()).replace('-', "−");
        let at = pos2((end + moved) / 2.0, rect.bottom() - 14.0);
        painter.text(at, Align2::CENTER_CENTER, said, FontId::proportional(size::SMALL), words);
        x = moved;
    }
}

/// The outline as lines.
fn stroke(painter: &egui::Painter, path: &BezPath, at: egui::Pos2, scale: f32, stroke: Stroke) {
    let place = Affine::new([f64::from(scale), 0.0, 0.0, -f64::from(scale), f64::from(at.x), f64::from(at.y)]);
    let mut points: Vec<egui::Pos2> = Vec::new();
    let close = |points: &mut Vec<egui::Pos2>, closed: bool| {
        if points.len() > 1 {
            let points = std::mem::take(points);
            painter.add(if closed { Shape::closed_line(points, stroke) } else { Shape::line(points, stroke) });
        } else {
            points.clear();
        }
    };
    let elements = path.elements().iter().map(|element| place * *element);
    kurbo::flatten(elements, 0.2, |element| match element {
        PathEl::MoveTo(to) => {
            close(&mut points, false);
            points.push(pos2(to.x as f32, to.y as f32));
        }
        PathEl::LineTo(to) => points.push(pos2(to.x as f32, to.y as f32)),
        PathEl::ClosePath => close(&mut points, true),
        _ => {}
    });
    close(&mut points, false);
}

/// The letters of the font in front, when it has them all.
fn of_font(cx: &Cx<'_>) -> Option<Letters> {
    let (doc, font, master) = (cx.doc()?, cx.font()?, cx.master()?);
    let here: &Master = font.masters.iter().find(|one| one.id == master)?;
    let letter = |of: char, master: &str| {
        let glyph = font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&u32::from(of)))?;
        let layer = glyph.layer(master)?;
        let path = cx.letters.outline(doc, &glyph.name, master)?;
        if path.elements().is_empty() {
            return None;
        }
        let nodes = layer.shapes.iter().filter_map(|shape| match shape {
            Drawn::Path(path) => Some(path),
            _ => None,
        });
        let nodes = nodes.flat_map(|path| path.nodes.iter()).filter(|node| node.kind != NodeKind::OffCurve);
        let nodes = nodes.take(400).map(|node| (Point::new(node.x, node.y), node.smooth)).collect();
        Some(Letter { path, nodes, advance: layer.width })
    };
    let other = font.masters.iter().find(|one| one.id != master).map_or(master, |one| &one.id);
    let n = letter('n', master)?;
    let metrics = metrics(font, here);
    Some(Letters {
        other: letter('n', other).unwrap_or_else(|| n.clone()),
        behind: letter('o', master)?,
        kerned: [letter('T', master)?, letter('o', master)?, letter('y', master)?],
        n,
        units: f64::from(font.units_per_em),
        ascender: metrics[0],
        x_height: metrics[1],
        descender: metrics[2],
    })
}

/// The ascender, x-height and descender of a master.
fn metrics(font: &Font, master: &Master) -> [f64; 3] {
    let units = f64::from(font.units_per_em);
    [("ascender", 0.8), ("x-height", 0.5), ("descender", -0.2)].map(|(kind, or)| font.metric_pos(master, kind, or * units))
}

/// The outline of a letter of a typeface, and the points on it.
#[derive(Default)]
struct Pen {
    path: BezPath,
    nodes: Vec<(Point, bool)>,
}

impl Pen {
    fn on(&mut self, x: f32, y: f32, smooth: bool) -> Point {
        let at = Point::new(f64::from(x), f64::from(y));
        self.nodes.push((at, smooth));
        at
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to((f64::from(x), f64::from(y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.on(x, y, false);
        self.path.line_to(to);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let to = self.on(x, y, true);
        self.path.quad_to(Point::new(f64::from(cx), f64::from(cy)), to);
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let to = self.on(x, y, true);
        self.path.curve_to(Point::new(f64::from(ax), f64::from(ay)), Point::new(f64::from(bx), f64::from(by)), to);
    }

    fn close(&mut self) {
        self.path.close_path();
    }
}

/// The letters of the typeface the window's words are written in.
fn of_typeface(ui: &Ui) -> Option<Letters> {
    let data = ui.ctx().fonts(|fonts| {
        let definitions = fonts.definitions();
        let name = definitions.families.get(&egui::FontFamily::Proportional)?.first()?;
        let data = definitions.font_data.get(name)?;
        Some((data.font.as_ref().as_ref().to_vec(), data.index))
    })?;
    let font = FontRef::from_index(&data.0, data.1).ok()?;
    let measures = font.metrics(Size::unscaled(), LocationRef::default());
    let widths = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let letter = |of: char| {
        let glyph = font.charmap().map(of)?;
        let mut pen = Pen::default();
        let outline = font.outline_glyphs().get(glyph)?;
        outline.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).ok()?;
        Some(Letter { path: Arc::new(pen.path), nodes: pen.nodes, advance: f64::from(widths.advance_width(glyph)?) })
    };
    let units = f64::from(measures.units_per_em);
    let n = letter('n')?;
    Some(Letters {
        other: n.clone(),
        behind: letter('o')?,
        kerned: [letter('T')?, letter('o')?, letter('y')?],
        n,
        units,
        ascender: f64::from(measures.ascent),
        x_height: measures.x_height.map_or(0.5 * units, f64::from),
        descender: f64::from(measures.descent),
    })
}
