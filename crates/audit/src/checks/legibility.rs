//! The in-vehicle legibility checks of the `legibility` profile (`check.vendor.iso15008*`): five
//! measurements of one compiled font at its default location against the limits ISO 15008 sets for
//! in-vehicle displays.
//!
//! The measurements and limits follow the `iso15008` checks of FontBakery 1.1.0
//! (https://github.com/fonttools/fontbakery, Apache License 2.0, Copyright the FontBakery
//! authors). Passing them does not show that a font complies with the standard. Characters are
//! found through `cmap`, and the outline crossings are counted on the flattened outline, so a node
//! that lies exactly at the x-height counts once.

use glyphcraft_geom::{BezPath, PathEl, Point, Rect, flatten};
use read_fonts::TableProvider;
use read_fonts::types::GlyphId;
use skrifa::MetadataProvider;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::{LocationRef, Size};

use crate::contour::tight_box;
use crate::services::{ShapeRequest, ShapedGlyph};
use crate::{BinaryCtx, Hit, Location, Params, Sink, num};

/// How far, in font units, a flattened outline may run from its curves.
const FLATNESS: f64 = 0.1;
/// Most path elements one measured glyph has.
const MAX_ELEMENTS: usize = 10_000;

struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.push(PathEl::MoveTo(point(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(PathEl::LineTo(point(x, y)));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.push(PathEl::QuadTo(point(cx0, cy0), point(x, y)));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.push(PathEl::CurveTo(point(cx0, cy0), point(cx1, cy1), point(x, y)));
    }
    fn close(&mut self) {
        self.push(PathEl::ClosePath);
    }
}

impl Pen {
    /// One element past the limit is kept, so an outline over it can be told from one at it.
    fn push(&mut self, element: PathEl) {
        if self.0.elements().len() <= MAX_ELEMENTS {
            self.0.push(element);
        }
    }
}

fn point(x: f32, y: f32) -> Point {
    Point::new(f64::from(x), f64::from(y))
}

/// One character as the font draws it.
struct Drawn {
    outline: BezPath,
    bounds: Rect,
    advance: f64,
}

impl Drawn {
    fn left(&self) -> f64 {
        self.bounds.x0
    }
    fn right(&self) -> f64 {
        self.advance - self.bounds.x1
    }
}

fn glyph(ctx: &BinaryCtx<'_>, c: char) -> Result<GlyphId, String> {
    ctx.font.charmap().map(c).ok_or_else(|| format!("the font maps no glyph to \"{c}\""))
}

fn advance(ctx: &BinaryCtx<'_>, c: char) -> Result<f64, String> {
    let gid = glyph(ctx, c)?;
    let metrics = ctx.font.glyph_metrics(Size::unscaled(), LocationRef::default());
    metrics.advance_width(gid).map(f64::from).ok_or_else(|| format!("\"{c}\" has no advance width"))
}

/// The glyph of `c`, which must have an outline.
fn draw(ctx: &BinaryCtx<'_>, c: char) -> Result<Drawn, String> {
    let gid = glyph(ctx, c)?;
    let none = || format!("\"{c}\" has no outline that can be measured");
    let outline = ctx.font.outline_glyphs().get(gid).ok_or_else(none)?;
    let mut pen = Pen(BezPath::new());
    outline.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).map_err(|_| none())?;
    let elements = pen.0.elements().len();
    if elements == 0 || elements > MAX_ELEMENTS {
        return Err(none());
    }
    let bounds = tight_box(&pen.0);
    if ![bounds.x0, bounds.y0, bounds.x1, bounds.y1].iter().all(|v| v.is_finite()) {
        return Err(none());
    }
    Ok(Drawn { outline: pen.0, bounds, advance: advance(ctx, c)? })
}

/// Where the outline crosses the horizontal line at `y`, left to right.
fn crossings(outline: &BezPath, y: f64) -> Vec<f64> {
    let mut found = Vec::new();
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    flatten(outline.iter(), FLATNESS, |element| {
        let next = match element {
            PathEl::MoveTo(p) => {
                start = p;
                last = p;
                return;
            }
            PathEl::LineTo(p) => p,
            PathEl::ClosePath => start,
            // Flattening yields no curves.
            PathEl::QuadTo(..) | PathEl::CurveTo(..) => return,
        };
        // An edge holds its lower end and not its upper one.
        if (last.y <= y) != (next.y <= y) {
            found.push(last.x + (next.x - last.x) * (y - last.y) / (next.y - last.y));
        }
        last = next;
    });
    found.sort_by(f64::total_cmp);
    found
}

/// The lowercase l, the x coordinates where it crosses the x-height, and the stem width between
/// them. The l must be one contour that the x-height crosses twice.
fn stem(ctx: &BinaryCtx<'_>) -> Result<(Drawn, [f64; 2], f64), String> {
    let x_height = ctx.font.os2().ok().and_then(|t| t.sx_height()).filter(|h| *h > 0).ok_or("OS/2 gives no x-height")?;
    let l = draw(ctx, 'l')?;
    let contours = l.outline.elements().iter().filter(|e| matches!(e, PathEl::MoveTo(_))).count();
    let at = crossings(&l.outline, f64::from(x_height));
    match at.as_slice() {
        [a, b] if contours == 1 && b > a => {
            let (a, b) = (*a, *b);
            Ok((l, [a, b], b - a))
        }
        _ => Err("no stem width: \"l\" is not one contour that the x-height crosses twice".into()),
    }
}

/// What the `kern` feature adds between `left` and `right`, in font units.
fn kerning(ctx: &BinaryCtx<'_>, left: char, right: char) -> Result<f64, String> {
    let requests =
        [0, 1].map(|on| ShapeRequest { text: [left, right].iter().collect(), features: vec![("kern".to_string(), on)], ..ShapeRequest::default() });
    let shaped = ctx.services.shape_all(ctx.shaper_bytes(), &requests).map_err(|u| u.reason)?;
    let width = |glyphs: &[ShapedGlyph]| glyphs.iter().map(|g| f64::from(g.x_advance)).sum::<f64>();
    let [off, on] = shaped.as_slice() else { return Err("shaping gave no result".into()) };
    Ok(width(on) - width(off))
}

fn place(table: &str) -> Location {
    Location { table: Some(table.to_string()), ..Location::default() }
}

/// Reports a measurement that cannot be made as a skipped check.
fn run(sink: &mut Sink, measure: impl FnOnce(&mut Sink) -> Result<(), String>) {
    if let Err(reason) = measure(sink) {
        sink.skip(reason);
    }
}

/// `check.vendor.iso15008Proportions`: the H is 0.65 to 0.80 times as wide as it is high.
pub(crate) fn proportions(ctx: &BinaryCtx<'_>, _: &Params<'_>, sink: &mut Sink) {
    run(sink, |sink| {
        let h = draw(ctx, 'H')?.bounds;
        if h.height() <= 0.0 {
            return Err("\"H\" has no height".into());
        }
        let ratio = h.width() / h.height();
        if !(0.65..=0.80).contains(&ratio) {
            let message = format!("\"H\" is {} times as wide as it is high; 0.65 to 0.8 is wanted.", num(ratio));
            sink.push(Hit::new("h-proportion", message).data("actual", ratio).place(place("glyf")));
        }
        Ok(())
    });
}

/// `check.vendor.iso15008StemWidth`: the stem is 0.10 to 0.20 times the ascender.
pub(crate) fn stem_width(ctx: &BinaryCtx<'_>, _: &Params<'_>, sink: &mut Sink) {
    run(sink, |sink| {
        let (_, _, width) = stem(ctx)?;
        let ascender = ctx.font.hhea().map(|t| f64::from(t.ascender().to_i16())).ok().filter(|a| *a > 0.0).ok_or("hhea has no ascender")?;
        let ratio = width / ascender;
        if !(0.10..=0.20).contains(&ratio) {
            let message = format!(
                "The stem of \"l\" ({} {units}) is {} times hhea.ascender ({}); 0.1 to 0.2 is wanted.",
                num(width),
                num(ratio),
                num(ascender),
                units = glyphcraft_model::noun(num(width), "unit", "units")
            );
            sink.push(Hit::new("stem-to-ascender", message).data("actual", ratio).data("stem", width).place(place("hhea")));
        }
        Ok(())
    });
}

/// `check.vendor.iso15008PairSpacing`: the space between two stems (l l) is 1.5 to 2.4 stems, the
/// space between a stem and a diagonal (l v) more than 0.85 stems, and two diagonals (v v) do not
/// touch.
pub(crate) fn pair_spacing(ctx: &BinaryCtx<'_>, _: &Params<'_>, sink: &mut Sink) {
    run(sink, |sink| {
        let (l, [first, last], width) = stem(ctx)?;
        let v = draw(ctx, 'v')?;
        let l_right = l.advance - last;
        let straight = l_right + kerning(ctx, 'l', 'l')? + first;
        let mixed = l_right + kerning(ctx, 'l', 'v')? + v.left();
        let diagonal = v.right() + kerning(ctx, 'v', 'v')? + v.left();
        let hit =
            |code: &'static str, message: String, gap: f64| Hit::new(code, message).data("actual", gap).data("stem", width).place(place("hmtx"));
        if !(1.5..=2.4).contains(&(straight / width)) {
            let message = format!(
                "The space between the stems of \"ll\" is {} {units}; {} to {} is wanted (1.5 to 2.4 stems).",
                num(straight),
                num(1.5 * width),
                num(2.4 * width),
                units = glyphcraft_model::noun(num(straight), "unit", "units")
            );
            sink.push(hit("stem-stem-spacing", message, straight));
        }
        if mixed / width <= 0.85 {
            let message = format!(
                "The space between \"l\" and \"v\" is {} {units}; more than {} is wanted (0.85 stems).",
                num(mixed),
                num(0.85 * width),
                units = glyphcraft_model::noun(num(mixed), "unit", "units")
            );
            sink.push(hit("stem-diagonal-spacing", message, mixed));
        }
        if diagonal <= 0.0 {
            sink.push(hit(
                "diagonals-touch",
                format!(
                    "The diagonals of \"vv\" touch: the space between them is {} {units}.",
                    num(diagonal),
                    units = glyphcraft_model::noun(num(diagonal), "unit", "units")
                ),
                diagonal,
            ));
        }
        Ok(())
    });
}

/// `check.vendor.iso15008SpaceWidth`: the space between two words (the right side of m, the space
/// and the left side of n) is 2.5 to 3 times the space between l and m.
pub(crate) fn space_width(ctx: &BinaryCtx<'_>, _: &Params<'_>, sink: &mut Sink) {
    run(sink, |sink| {
        let x_height = ctx.font.os2().ok().and_then(|t| t.sx_height()).filter(|h| *h > 0).ok_or("OS/2 gives no x-height")?;
        let l = draw(ctx, 'l')?;
        let right_stem = *crossings(&l.outline, f64::from(x_height)).last().ok_or("\"l\" does not reach the x-height")?;
        let (m, n) = (draw(ctx, 'm')?, draw(ctx, 'n')?);
        let letters = l.advance - right_stem + kerning(ctx, 'l', 'm')? + m.left();
        if letters <= 0.0 {
            return Err("\"l\" and \"m\" leave no space between them".into());
        }
        let words = advance(ctx, ' ')? + m.right() + n.left();
        if !(2.5..=3.0).contains(&(words / letters)) {
            let message = format!(
                "The space between words is {} {units}; {} to {} is wanted (2.5 to 3 times the space between \"l\" and \"m\").",
                num(words),
                num(2.5 * letters),
                num(3.0 * letters),
                units = glyphcraft_model::noun(num(words), "unit", "units")
            );
            sink.push(Hit::new("word-spacing", message).data("actual", words).data("letterSpace", letters).place(place("hmtx")));
        }
        Ok(())
    });
}

/// `check.vendor.iso15008LineSpacing`: with the typographic line metrics, the descender of g and
/// the ascender of h on the next line are at least one stem apart.
pub(crate) fn line_spacing(ctx: &BinaryCtx<'_>, _: &Params<'_>, sink: &mut Sink) {
    run(sink, |sink| {
        let (_, _, width) = stem(ctx)?;
        let os2 = ctx.font.os2().map_err(|_| "the font has no readable 'OS/2' table")?;
        let (g, h) = (draw(ctx, 'g')?.bounds, draw(ctx, 'h')?.bounds);
        let gap = g.y0 - f64::from(os2.s_typo_descender()) + f64::from(os2.s_typo_line_gap()) + f64::from(os2.s_typo_ascender()) - h.y1;
        if gap < width {
            let message = format!(
                "Lines of \"g\" over \"h\" are {} {units} apart with the typographic metrics; at least one stem ({}) is wanted.",
                num(gap),
                num(width),
                units = glyphcraft_model::noun(num(gap), "unit", "units")
            );
            sink.push(Hit::new("line-spacing", message).data("actual", gap).data("stem", width).place(place("OS/2")));
        }
        Ok(())
    });
}
